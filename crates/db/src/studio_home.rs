//! The studio home (UX redesign S2): what needs the studio, what waits on clients, what runs.
//!
//! The one source of the studio home (`GET /api/home/studio`), the "Now" lines of a project
//! (`GET /api/projects/{id}/overview`) and the daily summary (`notify::digest`). It copies no
//! rule: what waits on a client is `domain::needs_you::needs` over
//! `client_progress::needs_facts_many`, health is `PlanFacts::health_reason`, the review states
//! are `review_state::for_projects`, the clashes are `clashes::open`.
//!
//! **Who sees what.** The caller is a [`Principal`]; a project is listed only when
//! `can(ProjectView)` holds, and a "needs you" row only when the caller holds the capability its
//! action takes. Runs in the caller's RLS context, or as the notifier with the person's loaded
//! principal. A preview of a studio person shows that person's rows (every write stays refused).
//!
//! **Cost.** A fixed number of statements, however many projects (test
//! `tests/statement_count.rs`).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use domain::can::{can, sees_artist_names};
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::needs_you::{Need, NeedDetail, NeedPowers, NeedsFacts, needs, required_caps};
use domain::planning::{self, MilestoneKind, PlanStatus, Stage, stage, today_ist};
use domain::principal::{Principal, Side};
use domain::qc::QcState;
use domain::review::ReviewState;
use domain::schedule::Calendar;
use domain::studio_home::{
    BookedWork, HomeAction, InvitedPerson, MAX_BOOKED, NewDateSuggestion, QcLine, RunningProject,
    StudioItem, StudioItemKind, pushed_by_delay, sort_needs_you, sort_running, sort_waiting,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::projects::PlanFacts;
use crate::review_state::MilestoneReview;

/// SQL over `app.comments c`: the studio made this fix and it waits for the next version.
const FIX_DONE: &str = "exists (select 1 from app.comment_done d where d.comment_id = c.id)";
/// SQL over `app.comments c`: sent, and not closed or answered by a version. With [`FIX_DONE`]
/// taken out it is what is still to be done.
const LIVE: &str = "c.status in ('open', 'in_progress', 'reopened')";

/// The three groups.
#[derive(Debug, Clone, Default)]
pub struct StudioHome {
    pub needs_you: Vec<StudioItem>,
    pub waiting: Vec<StudioItem>,
    pub running: Vec<RunningProject>,
    /// The plan facts and the studio-side review states behind them, by project.
    pub facts: HashMap<Uuid, PlanFacts>,
    pub reviews: HashMap<Uuid, Vec<MilestoneReview>>,
}

#[derive(sqlx::FromRow)]
struct Project {
    id: Uuid,
    name: String,
    company: String,
    created_on: NaiveDate,
    archived: bool,
}

#[derive(sqlx::FromRow)]
struct Unassigned {
    project_id: Uuid,
    milestone: Uuid,
    milestone_name: String,
    version: Uuid,
    number: i32,
    client_number: Option<i32>,
    since: DateTime<Utc>,
    comments: Vec<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Ready {
    project_id: Uuid,
    milestone: Uuid,
    milestone_name: String,
    version: Uuid,
    number: i32,
    client_number: Option<i32>,
    is_final: bool,
    taken_back: bool,
    ready_at: DateTime<Utc>,
    qc_required: bool,
    by_artist: bool,
    /// A review version where the artists share that none of them can share
    /// (`app.not_for_artists`): it is the Lead's row (finals and "the Lead shares" always are).
    #[sqlx(skip)]
    for_lead: bool,
}

#[derive(sqlx::FromRow)]
struct Extra {
    project_id: Uuid,
    request: Uuid,
    round: i32,
    comments: i32,
    milestone: Uuid,
    milestone_name: String,
    version: Uuid,
    number: i32,
    client_number: Option<i32>,
    asked: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct Delay {
    project_id: Uuid,
    flag: Uuid,
    milestone: Option<Uuid>,
    milestone_name: Option<String>,
    version: Option<Uuid>,
    expected_on: NaiveDate,
    arrived_on: NaiveDate,
    /// Working days already moved or kept for that version (0127).
    decided: i64,
}

#[derive(sqlx::FromRow)]
struct Invited {
    project_id: Uuid,
    user_id: Uuid,
    name: String,
    caps: Vec<String>,
    invitation: Uuid,
    invited_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

impl Invited {
    /// When the invitation last went out: sending it again (with a plan, say) only renews how
    /// long it is valid.
    fn sent_at(&self) -> DateTime<Utc> {
        self.invited_at
            .max(self.expires_at - crate::invitations::ttl())
    }
}

/// Everything loaded about the projects.
struct Loaded {
    needs: HashMap<Uuid, NeedsFacts>,
    unassigned: Vec<Unassigned>,
    ready: Vec<Ready>,
    /// Of `ready`, the review versions the person made or uploaded to (`app.version_makers`) and
    /// may share as an artist, on a project where the artists share (`app.artist_may_share`):
    /// their own row (3.5). A draft only freelancers made is the Lead's row (round 3, 4.1).
    mine: HashSet<Uuid>,
    /// The stored time zones of each project's client people who may answer
    /// (`delays::answerer_zones`): the client's own day (D15).
    zones: HashMap<Uuid, Vec<Option<String>>>,
    /// Who passed QC on the review versions in `ready`.
    qc_passed: HashMap<Uuid, String>,
    extra: Vec<Extra>,
    delays: Vec<Delay>,
    invited: Vec<Invited>,
    delivered_at: HashMap<Uuid, DateTime<Utc>>,
    /// The current studio note of each project (the notifier gets every studio's).
    notes: HashMap<Uuid, (String, DateTime<Utc>)>,
    /// UX 10.5: client reviews that start within a week (or started) with nobody on them.
    nobody: Vec<Nobody>,
}

#[derive(sqlx::FromRow)]
struct Nobody {
    project_id: Uuid,
    milestone: Uuid,
    milestone_name: String,
    planned_start: NaiveDate,
}

/// How far ahead a client review with nobody on it becomes a row (UX 10.5).
const NOBODY_AHEAD_DAYS: i64 = 7;

/// The client pressed "Something doesn't work" on the sent plan (decisions.md 8, M9): one row per
/// open question, for people who may send the plan on that project.
async fn plan_questions(
    conn: &mut PgConnection,
    p: &Principal,
    projects: &[Project],
) -> Result<Vec<StudioItem>, sqlx::Error> {
    let mine: Vec<&Project> = projects
        .iter()
        .filter(|x| !x.archived && can(p, Cap::PlanSend, Some(ProjectId(x.id))))
        .collect();
    let ids: Vec<ProjectId> = mine.iter().map(|x| ProjectId(x.id)).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    Ok(crate::plan_questions::open_plan_questions(conn, &ids)
        .await?
        .into_iter()
        .filter_map(|q| {
            let x = mine.iter().find(|x| x.id == q.project_id)?;
            Some(StudioItem {
                project_id: Some(x.id),
                project_name: Some(x.name.clone()),
                client_company_name: Some(x.company.clone()),
                plan_version: Some(q.version),
                question_id: Some(q.id),
                asked_by_name: Some(q.asked_by_name),
                question: Some(q.body),
                since_on: Some(today_ist(q.asked_at)),
                actions: vec![HomeAction::AnswerPlanQuestion],
                ..StudioItem::new(
                    StudioItemKind::PlanQuestion,
                    format!("plan_question:{}", q.id),
                )
            })
        })
        .collect())
}

/// The day the lists are for.
struct Day<'a> {
    now: DateTime<Utc>,
    today: NaiveDate,
    cal: Calendar<'a>,
}

impl Day<'_> {
    /// The client's own day on project `x` (D15; round 3, 4.2): a New York client is not late
    /// during their own due day, though it is already the next day in IST.
    fn client_today(&self, loaded: &Loaded, x: Uuid) -> NaiveDate {
        domain::notify::quiet::client_day(
            self.now,
            loaded
                .zones
                .get(&x)
                .into_iter()
                .flatten()
                .map(Option::as_deref),
        )
    }
}

/// The lists of `p` on the IST day of `now`. With `only`, one project's rows (a double-booking
/// counts when one of its things is in the project); an archived project then has its facts and
/// no rows. Anyone who is not studio gets nothing.
pub async fn load(
    conn: &mut PgConnection,
    p: &Principal,
    only: Option<ProjectId>,
    now: DateTime<Utc>,
) -> Result<StudioHome, sqlx::Error> {
    if p.side != Side::Studio {
        return Ok(StudioHome::default());
    }
    // A preview shows the person's own lists: `can` would refuse every action inside it.
    let mut person = p.clone();
    person.preview_of = None;
    let p = &person;
    let sees = |id| can(p, Cap::ProjectView, Some(id));
    let mut projects: Vec<Project> = sqlx::query_as(
        "select p.id, p.name, c.name as company, \
                (p.created_at at time zone 'Asia/Kolkata')::date as created_on, \
                p.archived_at is not null as archived \
         from app.projects p \
         join app.companies c on c.id = p.client_company_id and c.studio_id = p.studio_id \
         where p.studio_id = $1 \
           and (p.id = $2 or ($2::uuid is null and p.archived_at is null)) \
         order by p.name, p.id",
    )
    .bind(p.studio_id.as_uuid())
    .bind(only.map(|o| o.as_uuid()))
    .fetch_all(&mut *conn)
    .await?;
    projects.retain(|x| sees(ProjectId(x.id)));
    let ids: Vec<Uuid> = projects.iter().map(|x| x.id).collect();

    let (weekdays, holidays) = crate::calendar::working_days(conn, p.studio_id.as_uuid()).await?;
    let day = Day {
        now,
        today: today_ist(now),
        cal: Calendar {
            weekdays: &weekdays,
            holidays: &holidays,
        },
    };
    let typed: Vec<ProjectId> = ids.iter().copied().map(ProjectId).collect();
    let reviews = crate::review_state::for_projects(conn, &typed, Side::Studio).await?;
    let facts = crate::projects::facts_many(conn, &ids, &reviews).await?;
    let needs =
        crate::client_progress::needs_facts_loaded(conn, &typed, Some(reviews.clone())).await?;
    let mut loaded = rows(conn, &ids, needs, now).await?;
    let own: Vec<Uuid> = loaded
        .ready
        .iter()
        .filter(|r| !r.is_final && r.by_artist)
        .map(|r| r.version)
        .collect();
    // Always the one statement, however many there are (`tests/statement_count.rs`): whether the
    // person is a freelancer, and their own drafts. Only what they made or uploaded to (4.1): the
    // help says artists share the versions they made.
    let (freelancer, mine): (bool, Vec<Uuid>) = sqlx::query_as(
        "select exists (select 1 from app.studio_memberships \
                        where user_id = $2 and is_freelancer), \
                array(select x from unnest($1::uuid[]) x \
                      where $2 = any(app.version_makers(x)) and app.artist_may_share(x, $2))",
    )
    .bind(&own)
    .bind(p.user_id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    // A freelancer hands nothing to a client (D12), whatever their role holds.
    if freelancer {
        loaded.ready.clear();
    } else {
        loaded.mine = mine.into_iter().collect();
    }
    loaded.zones = crate::delays::answerer_zones(conn, Some(&ids)).await?;

    let mut out = StudioHome::default();
    for x in projects.iter().filter(|x| !x.archived) {
        if let Some(f) = facts.get(&x.id) {
            let states = reviews.get(&x.id).map_or(&[][..], Vec::as_slice);
            one_project(&mut out, p, x, f, states, &loaded, &day);
        }
    }
    if can(p, Cap::ScheduleEdit, None) {
        let names = sees_artist_names(p);
        out.needs_you.extend(
            crate::clashes::open(conn, p.studio_id, &day.cal, day.today, sees)
                .await?
                .into_iter()
                .filter(|c| only.is_none_or(|o| c.items.iter().any(|i| i.project == o)))
                .map(|c| clash_item(c, names)),
        );
    }
    out.needs_you
        .extend(plan_questions(conn, p, &projects).await?);
    sort_needs_you(&mut out.needs_you, day.today);
    sort_waiting(&mut out.waiting);
    sort_running(&mut out.running);
    out.facts = facts;
    out.reviews = reviews;
    Ok(out)
}

fn clash_item(c: crate::clashes::Clash, names: bool) -> StudioItem {
    let booked = c
        .items
        .iter()
        .take(MAX_BOOKED)
        .map(|i| BookedWork {
            project_id: i.project.as_uuid(),
            project_name: i.project_name.clone(),
            milestone_id: i.milestone.as_uuid(),
            task_id: i.task.map(|t| t.as_uuid()),
            name: i.name.clone(),
        })
        .collect();
    StudioItem {
        person_id: Some(c.person.as_uuid()),
        from: Some(c.span.start),
        to: Some(c.span.end),
        since_on: Some(c.span.start),
        booked: Some(booked),
        booked_count: Some(u32::try_from(c.items.len()).unwrap_or(u32::MAX)),
        actions: vec![HomeAction::FixDoubleBooking],
        ..StudioItem::new(StudioItemKind::DoubleBooking, c.key())
    }
    .with_person_name(names.then_some(c.person_name))
}

/// The rows of one running project.
fn one_project(
    out: &mut StudioHome,
    p: &Principal,
    x: &Project,
    f: &PlanFacts,
    reviews: &[MilestoneReview],
    loaded: &Loaded,
    day: &Day<'_>,
) {
    let may = |cap| can(p, cap, Some(ProjectId(x.id)));
    let plan = f.planning();
    let delivered = stage(&plan) == Stage::Delivered;
    let item = |kind, key| StudioItem {
        project_id: Some(x.id),
        project_name: Some(x.name.clone()),
        client_company_name: Some(x.company.clone()),
        ..StudioItem::new(kind, key)
    };
    let position_of = |milestone: Uuid| {
        f.milestone_names
            .iter()
            .find(|(_, (id, _))| *id == milestone)
            .map(|(position, _)| *position)
    };
    // The date change a delay of `days` on `milestone` suggests, for who may ask for one.
    let new_date = |milestone: Option<Uuid>, days: i64| -> Option<NewDateSuggestion> {
        if f.pending_date_change || !may(Cap::DateChangeRequest) {
            return None;
        }
        let from = milestone.and_then(position_of).unwrap_or(0);
        let (position, agreed_date, suggested_date) =
            pushed_by_delay(&f.milestones, from, days, day.today, &day.cal)?;
        let (milestone_id, milestone_name) = f.milestone_names.get(&position)?.clone();
        Some(NewDateSuggestion {
            milestone_id,
            milestone_name,
            agreed_date,
            suggested_date,
        })
    };

    // The milestone's day: when a row about it starts to cost.
    let milestone_due = |milestone: Uuid| {
        // On hold no day counts: nothing about it is late.
        position_of(milestone)
            .filter(|_| f.on_hold.is_none())
            .and_then(|p| f.milestones.iter().find(|m| m.position == p))
            .filter(|m| !m.dates_placeholder)
            .map(planning::due)
    };

    // Late work: the client agreed to a day that has passed. The sentence they read is the
    // Lead's note; without one they read only "Late".
    for (position, agreed) in planning::missed_agreed(&plan, day.today) {
        let Some((milestone, name)) = f.milestone_names.get(&position).cloned() else {
            continue;
        };
        let reason = crate::notes::late_reason(loaded.notes.get(&x.id), agreed);
        let told = reason.is_some();
        let new_date = new_date(Some(milestone), (day.today - agreed).num_days());
        let mut actions = Vec::new();
        if !told && may(Cap::StudioNotePost) {
            actions.push(HomeAction::WriteReason);
        }
        if new_date.is_some() {
            actions.push(HomeAction::AskNewDate);
        }
        if actions.is_empty() {
            continue;
        }
        let shown = reviews
            .iter()
            .find(|r| r.milestone_id.as_uuid() == milestone);
        let row = StudioItem {
            milestone_id: Some(milestone),
            milestone_name: Some(name),
            client_number: shown.and_then(|r| r.client_number),
            client_told: Some(told),
            client_reason: reason,
            new_date,
            actions,
            ..item(StudioItemKind::LateWork, format!("late_work:{milestone}"))
        };
        out.needs_you.push(row.due(Some(agreed), day.today));
    }
    if may(Cap::ExtraRoundDecide) {
        for e in loaded.extra.iter().filter(|e| e.project_id == x.id) {
            let row = StudioItem {
                milestone_id: Some(e.milestone),
                milestone_name: Some(e.milestone_name.clone()),
                version_id: Some(e.version),
                version_number: Some(e.number),
                client_number: e.client_number,
                round_number: Some(e.round),
                request_id: Some(e.request),
                comment_count: Some(e.comments),
                since_on: Some(today_ist(e.asked)),
                actions: vec![HomeAction::DecideExtraRound],
                ..item(
                    StudioItemKind::ExtraRound,
                    format!("extra_round:{}", e.request),
                )
            };
            out.needs_you
                .push(row.due(milestone_due(e.milestone), day.today));
        }
    }
    if may(Cap::CommentAssign) {
        for u in loaded.unassigned.iter().filter(|u| u.project_id == x.id) {
            let row = StudioItem {
                milestone_id: Some(u.milestone),
                milestone_name: Some(u.milestone_name.clone()),
                version_id: Some(u.version),
                version_number: Some(u.number),
                client_number: u.client_number,
                comment_ids: Some(u.comments.clone()),
                since_on: Some(today_ist(u.since)),
                actions: vec![HomeAction::AssignComments],
                ..item(
                    StudioItemKind::UnassignedFeedback,
                    format!("unassigned_feedback:{}", u.version),
                )
            };
            out.needs_you
                .push(row.due(milestone_due(u.milestone), day.today));
        }
    }
    {
        // The Lead's rows; and (3.5) for an artist (no share of the Lead's here), the drafts they
        // may share themselves where the artists share.
        let lead = may(Cap::VersionShare);
        let rows = loaded.ready.iter().filter(|v| {
            v.project_id == x.id
                && if lead {
                    v.for_lead
                } else {
                    !v.is_final && loaded.mine.contains(&v.version)
                }
        });
        for v in rows {
            // Finals go out only once the final review is approved and a plan was confirmed.
            if v.is_final && !(f.ever_confirmed && final_review_approved(reviews)) {
                continue;
            }
            let action = if v.is_final {
                HomeAction::ReleaseFinal
            } else {
                HomeAction::ShareVersion
            };
            let row = StudioItem {
                milestone_id: Some(v.milestone),
                milestone_name: Some(v.milestone_name.clone()),
                version_id: Some(v.version),
                version_number: Some(v.number),
                client_number: v.client_number,
                taken_back: v.taken_back.then_some(true),
                qc: (!v.is_final).then(|| QcLine {
                    passed: loaded.qc_passed.contains_key(&v.version),
                    by: loaded
                        .qc_passed
                        .get(&v.version)
                        .filter(|_| may(Cap::PeopleViewArtistNames))
                        .cloned(),
                }),
                since_on: Some(today_ist(v.ready_at)),
                actions: vec![action],
                ..item(
                    StudioItemKind::VersionReadyToShare,
                    format!("version_ready_to_share:{}", v.version),
                )
            };
            out.needs_you
                .push(row.due(milestone_due(v.milestone), day.today));
        }
    }
    if may(Cap::TaskAssign) && !delivered {
        for n in loaded.nobody.iter().filter(|n| n.project_id == x.id) {
            let row = StudioItem {
                milestone_id: Some(n.milestone),
                milestone_name: Some(n.milestone_name.clone()),
                // Its start orders it among the rows; it is not "late" for having started.
                due_on: Some(n.planned_start),
                actions: vec![HomeAction::AssignPeople],
                ..item(
                    StudioItemKind::NobodyOnIt,
                    format!("nobody_on_it:{}", n.milestone),
                )
            };
            out.needs_you.push(row);
        }
    }
    // B19 (round 7, 5.2): keeping the dates is the team's (`milestone.edit`, nothing reaches the
    // client); moving them or asking the client for a new date is the Lead's.
    let (asks, keeps) = (may(Cap::DateChangeRequest), may(Cap::MilestoneEdit));
    if (asks || keeps) && !delivered && f.on_hold.is_none() {
        for d in loaded.delays.iter().filter(|d| d.project_id == x.id) {
            // 0127: the project page suggests the move for a review version; the row goes with
            // the suggestion (nothing left to decide: the days were moved while it was awaited).
            if d.version.is_some()
                && domain::delays::late_days(
                    d.expected_on,
                    d.arrived_on,
                    &f.pauses,
                    u32::try_from(d.decided).unwrap_or(u32::MAX),
                    &day.cal,
                ) == 0
            {
                continue;
            }
            let days = (d.arrived_on - d.expected_on).num_days();
            let new_date = new_date(d.milestone, days).filter(|_| d.version.is_none());
            let ask = if d.version.is_some() {
                asks.then_some(HomeAction::MoveDates)
            } else {
                new_date.is_some().then_some(HomeAction::AskNewDate)
            };
            let keep = keeps.then_some(HomeAction::SettleDelay);
            out.needs_you.push(StudioItem {
                milestone_id: d.milestone,
                milestone_name: d.milestone_name.clone(),
                version_id: d.version,
                flag_id: Some(d.flag),
                since_on: Some(d.arrived_on),
                due_on: Some(d.expected_on),
                arrived_on: Some(d.arrived_on),
                overdue_days: Some(days),
                new_date,
                actions: ask.into_iter().chain(keep).collect(),
                ..item(
                    StudioItemKind::ClientLate,
                    format!("client_late:{}", d.flag),
                )
            });
        }
    }
    if may(Cap::PlanSend) && f.plan == PlanStatus::Draft && !delivered {
        let unset = f
            .milestones
            .iter()
            .filter(|m| m.dates_placeholder && m.kind.client_facing())
            .count();
        out.needs_you.push(StudioItem {
            plan_update: Some(f.ever_confirmed),
            dates_to_set: Some(u32::try_from(unset).unwrap_or(u32::MAX)),
            // When a sent plan went back to draft is not stored: no age beats a wrong one.
            since_on: (!f.ever_sent).then_some(x.created_on),
            actions: vec![HomeAction::SendPlan],
            ..item(
                StudioItemKind::PlanNotSent,
                format!("plan_not_sent:{}", x.id),
            )
        });
    }

    // What waits on the client: the client's own Needs-you, which the reminders use too.
    let facts = loaded.needs.get(&x.id);
    let waits: Vec<Need> = facts
        .map(|n| needs(n, NeedPowers::default()))
        .unwrap_or_default();
    if may(Cap::ClientInvite)
        && let Some(n) = facts
    {
        // Somebody invited could answer something nobody active can.
        let needed = |caps: &[String]| {
            waits.iter().filter(|w| !w.client_lead_present).any(|w| {
                required_caps(w.kind, n.send_mode)
                    .iter()
                    .any(|c| caps.iter().any(|k| k == c.key()))
            })
        };
        let invited: Vec<InvitedPerson> = loaded
            .invited
            .iter()
            .filter(|i| i.project_id == x.id && needed(&i.caps))
            .map(|i| InvitedPerson {
                user_id: i.user_id,
                name: i.name.clone(),
                invitation_id: i.invitation,
                invited_on: today_ist(i.sent_at()),
                expired: i.expires_at <= day.now,
            })
            .collect();
        if let Some(since) = invited.iter().map(|i| i.invited_on).min() {
            // A link that ran out is of no use: send a new one first.
            let actions = if invited.iter().all(|i| i.expired) {
                vec![HomeAction::ResendInvitation]
            } else {
                vec![HomeAction::CopyMessage, HomeAction::ResendInvitation]
            };
            let due = waits
                .iter()
                .filter(|w| !w.client_lead_present)
                .filter_map(|w| w.due_on)
                .min();
            let row = StudioItem {
                invited: Some(invited),
                since_on: Some(since),
                actions,
                ..item(
                    StudioItemKind::ClientNotSignedIn,
                    format!("client_not_signed_in:{}", x.id),
                )
            };
            out.needs_you.push(row.due(due, day.today));
        }
    }
    if delivered && may(Cap::ProjectArchive) {
        out.needs_you.push(StudioItem {
            since_on: loaded.delivered_at.get(&x.id).map(|at| today_ist(*at)),
            actions: vec![HomeAction::ArchiveProject],
            ..item(
                StudioItemKind::DeliveredArchive,
                format!("delivered_archive:{}", x.id),
            )
        });
    }

    // Whether the client is late is counted on their own day, as the delay suggestions do.
    let client_today = day.client_today(loaded, x.id);
    // The date the client agreed for the delivery (a planned one promises nothing).
    let agreed_delivery = plan
        .milestones
        .iter()
        .find(|m| m.kind == MilestoneKind::Delivery && !m.dates_placeholder)
        .and_then(|m| m.agreed_date);
    for w in waits {
        // Invited people with a live link who could answer this once they signed in.
        let waiting_for: Vec<String> = match facts {
            Some(n) if !w.client_lead_present => {
                let caps = required_caps(w.kind, n.send_mode);
                loaded
                    .invited
                    .iter()
                    .filter(|i| i.project_id == x.id && i.expires_at > day.now)
                    .filter(|i| caps.iter().any(|c| i.caps.iter().any(|k| k == c.key())))
                    .map(|i| i.name.clone())
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut row = StudioItem {
            waiting_for: (!waiting_for.is_empty()).then_some(waiting_for),
            since_on: Some(w.since_on),
            client_can_answer: Some(w.client_lead_present),
            blocked_by_plan: w.blocked_by_plan.then_some(true),
            ..item(w.kind.into(), w.key)
        }
        .due(w.due_on, client_today);
        row.urgency = w.due_on.map(|due| {
            domain::urgency::urgency(w.since_on, due, client_today, agreed_delivery, &day.cal)
        });
        match w.detail {
            NeedDetail::Plan { version, update } => {
                row.plan_version = Some(version);
                row.plan_update = Some(update);
            }
            NeedDetail::Change {
                milestone_name,
                kind,
                from,
                to,
            } => {
                row.request_id = Some(w.subject);
                row.milestone_name = Some(milestone_name);
                row.change_kind = Some(kind);
                row.from = Some(from);
                row.to = to;
            }
            NeedDetail::Review {
                milestone_name,
                version,
                client_number,
            } => {
                row.milestone_id = reviews
                    .iter()
                    .find(|r| r.current_version == Some(version))
                    .map(|r| r.milestone_id.as_uuid());
                row.milestone_name = Some(milestone_name);
                row.version_id = Some(version.as_uuid());
                row.client_number = client_number;
            }
        }
        if may(Cap::ClientDecisionRecord) {
            row.actions.push(HomeAction::RecordAnswer);
        }
        row.actions.push(HomeAction::CopyMessage);
        // The client is late: the project page suggests the move (0127), no request needed, while
        // there are late days nobody moved or kept the dates for.
        let undecided = row.kind == StudioItemKind::Review
            && row.overdue_days.is_some()
            && reviews
                .iter()
                .find(|r| r.current_version.map(|v| v.as_uuid()) == row.version_id)
                .and_then(|r| Some((r.feedback_due_on?, r.decided_days)))
                .is_some_and(|(due, decided)| {
                    domain::delays::late_days(due, client_today, &f.pauses, decided, &day.cal) > 0
                });
        if undecided && may(Cap::DateChangeRequest) {
            row.actions.push(HomeAction::MoveDates);
        }
        out.waiting.push(row);
    }

    out.running.push(RunningProject {
        project_id: x.id,
        name: x.name.clone(),
        client_company_name: x.company.clone(),
        stage: stage(&plan),
        health: planning::health(&plan, day.today),
        health_reason: f.health_reason(day.today),
        next: f.next_date(),
        delivery_date: planning::delivery_date(&plan),
        on_hold: f.on_hold.is_some(),
    });
}

/// D23, from the loaded states: the delivery's own review when it has one, else the last
/// review's, is approved. The release itself checks again.
fn final_review_approved(reviews: &[MilestoneReview]) -> bool {
    let seen = || reviews.iter().filter(|r| r.current_version.is_some());
    seen()
        .find(|r| r.milestone_kind == MilestoneKind::Delivery)
        .or_else(|| seen().max_by_key(|r| r.position))
        .is_some_and(|r| r.state == ReviewState::Approved)
}

/// The rows behind the lists: one statement per kind.
async fn rows(
    conn: &mut PgConnection,
    ids: &[Uuid],
    needs: Vec<NeedsFacts>,
    now: DateTime<Utc>,
) -> Result<Loaded, sqlx::Error> {
    // Comments of a round that waits for a yes are not work yet (D6).
    let unassigned: Vec<Unassigned> = sqlx::query_as(&format!(
        "select c.project_id, m.id as milestone, m.name as milestone_name, v.id as version, \
                v.number, v.client_number, \
                min(case when c.status = 'reopened' then c.updated_at \
                         else coalesce(c.sent_at, c.created_at) end) as since, \
                array_agg(c.id order by c.number, c.id) as comments \
         from app.comments c \
         join app.milestones m on m.id = c.milestone_id \
         join app.versions v on v.id = c.version_id \
         where c.project_id = any($1) and c.side = 'client' and c.deleted_at is null and {LIVE} and not ({FIX_DONE}) \
           and not exists (select 1 from app.comment_assignments a where a.comment_id = c.id) \
           and not exists (select 1 from app.approval_requests q \
                           where q.round_id = c.round_id and q.status = 'pending') \
         group by c.project_id, m.id, m.name, v.id, v.number, v.client_number"
    ))
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;

    // The newest version of a milestone, by kind, when the client does not have it, no file is
    // still on its way to it, its files are all ready and at least one is new (a fresh "new version
    // from V2" is not a version yet). A withdrawn final was taken back on purpose: it is not offered
    // again.
    let mut ready: Vec<Ready> = sqlx::query_as(
        "select v.project_id, m.id as milestone, m.name as milestone_name, v.id as version, \
                v.number, v.client_number, v.kind = 'final' as is_final, \
                v.ever_shared as taken_back, greatest(v.created_at, i.ready_at) as ready_at, \
                p.qc_required, p.share_by = 'artist' as by_artist \
         from ( \
             select distinct on (milestone_id, kind) * from app.versions \
             where project_id = any($1) and deleted_at is null \
             order by milestone_id, kind, number desc) v \
         join app.milestones m on m.id = v.milestone_id \
         join app.projects p on p.id = v.project_id \
         join lateral ( \
             select count(*) as items, \
                    count(*) filter (where f.status = 'ready' and f.deleted_at is null) as ready, \
                    count(*) filter (where vi.carried_from_version_id is null) as fresh, \
                    max(f.ready_at) as ready_at \
             from app.version_items vi join app.files f on f.id = vi.file_id \
             where vi.version_id = v.id) i on true \
         where m.status <> 'done' and m.kind <> 'internal' \
           and i.items > 0 and i.items = i.ready and (i.fresh > 0 or v.ever_shared) \
           and ((v.kind = 'review' and v.visibility = 'internal' \
                 and not exists (select 1 from app.pending_shares s where s.version_id = v.id)) \
                or (v.kind = 'final' and v.released_at is null and v.withdrawn_at is null))",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;

    let candidates: Vec<Uuid> = ready.iter().map(|r| r.version).collect();
    let unfinished = crate::uploads::unfinished_for(conn, &candidates, now).await?;
    ready.retain(|r| !unfinished.iter().any(|u| u.version_id == r.version));
    // A review version is the Lead's row where the Lead shares, and where the artists do only when
    // none of them can share it; not while its share waits, nor while a colleague checks it or it
    // came back with "needs work"; where QC is required, once it passed.
    let review = |r: &Ready| !r.is_final;
    let review_ids: Vec<Uuid> = ready
        .iter()
        .filter(|r| review(r))
        .map(|r| r.version)
        .collect();
    let leads = crate::share_queue::not_for_artists(conn, &review_ids).await?;
    let qc = crate::qc::current(conn, &review_ids).await?;
    let passed = crate::share_queue::passed_names(conn, &qc).await?;
    let in_qc = |v: &Uuid| {
        qc.get(v)
            .is_some_and(|q| matches!(q.state, QcState::Asked | QcState::NeedsWork))
    };
    ready.retain(|r| {
        !review(r) || (!in_qc(&r.version) && (!r.qc_required || passed.contains_key(&r.version)))
    });
    for r in &mut ready {
        r.for_lead = !review(r) || !r.by_artist || leads.contains(&r.version);
    }

    let extra: Vec<Extra> = sqlx::query_as(
        "select q.project_id, q.id as request, r.number as round, (select count(*) from app.comments c where c.round_id = r.id and c.deleted_at is null)::int as comments, \
                m.id as milestone, m.name as milestone_name, v.id as version, v.number, \
                v.client_number, q.requested_at as asked \
         from app.approval_requests q \
         join app.rounds r on r.id = q.round_id \
         join app.milestones m on m.id = r.milestone_id \
         join app.versions v on v.id = r.version_id \
         where q.project_id = any($1) and q.kind = 'extra_round' and q.status = 'pending'",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;

    // Late answers the portal noted by itself and nobody settled. Asking the client for another
    // date afterwards, or sending the plan again, settles them too; a flag a person wrote was their own decision.
    let delays: Vec<Delay> = sqlx::query_as(
        "select f.project_id, f.id as flag, f.milestone_id as milestone, \
                m.name as milestone_name, f.version_id as version, f.expected_on, f.arrived_on, \
                (select coalesce(sum(s.days), 0) from app.date_shifts s \
                 where s.project_id = f.project_id and s.cause = 'client_late' \
                   and s.subject_id = f.version_id) as decided \
         from app.client_delay_flags f left join app.milestones m on m.id = f.milestone_id \
         where f.project_id = any($1) and f.source = 'auto' and f.settled_at is null \
           and not exists (select 1 from app.date_change_requests r \
                           where r.project_id = f.project_id and r.requested_at >= f.created_at) \
           and not exists (select 1 from app.plan_snapshots s \
                           where s.project_id = f.project_id and s.sent_at >= f.created_at)",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;

    // Invited client people with a live (not accepted, not withdrawn) invitation.
    let invited: Vec<Invited> = sqlx::query_as(
        "select pm.project_id, u.id as user_id, u.display_name as name, \
                array(select rc.cap_key from app.role_capabilities rc \
                      where rc.role_id = pm.role_id) as caps, \
                i.invitation_id as invitation, i.invited_at, i.expires_at \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.live_client_invitations($1) i \
           on i.project_id = pm.project_id and i.user_id = pm.user_id \
         where pm.project_id = any($1) and pm.role_id is not null and pm.status = 'invited' \
           and u.side = 'client' and u.status <> 'deactivated' \
         order by i.invited_at, u.id",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;

    // UX 10.5: a client review about to start with nobody on it (no person, no job given).
    let nobody: Vec<Nobody> = sqlx::query_as(
        "select m.project_id, m.id as milestone, m.name as milestone_name, m.planned_start \
         from app.milestones m \
         where m.project_id = any($1) and m.kind = 'review' and m.status <> 'done' \
           and not m.dates_placeholder and m.planned_start <= $2 \
           and not exists (select 1 from app.milestone_assignees a where a.milestone_id = m.id) \
           and not exists (select 1 from app.tasks t \
                           where t.milestone_id = m.id and t.assignee_user_id is not null) \
         order by m.planned_start, m.position",
    )
    .bind(ids)
    .bind(today_ist(now) + chrono::Duration::days(NOBODY_AHEAD_DAYS))
    .fetch_all(&mut *conn)
    .await?;

    let delivered: Vec<(Uuid, DateTime<Utc>)> = sqlx::query_as(
        "select project_id, completed_at from app.milestones \
         where project_id = any($1) and kind = 'delivery' and completed_at is not null",
    )
    .bind(ids)
    .fetch_all(&mut *conn)
    .await?;
    Ok(Loaded {
        needs: needs
            .into_iter()
            .map(|f| (f.project.as_uuid(), f))
            .collect(),
        unassigned,
        ready,
        mine: HashSet::new(),
        zones: HashMap::new(),
        qc_passed: passed,
        extra,
        delays,
        invited,
        delivered_at: delivered.into_iter().collect(),
        notes: crate::notes::current_all(conn).await?,
        nobody,
    })
}

// ---------------------------------------------------------------------------------------------
// The project page
// ---------------------------------------------------------------------------------------------

/// Comment counts of a milestone, over all its versions (what was not fixed stays with it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct CommentCounts {
    pub open: i64,
    pub unassigned: i64,
    pub done: i64,
}

/// The newest version of a milestone.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LatestVersion {
    pub id: Uuid,
    pub number: i32,
    pub client_number: Option<i32>,
    pub is_final: bool,
    /// The client has it now: shared, or released.
    pub with_client: bool,
    /// When it was given to the client (while `with_client`).
    pub given_at: Option<DateTime<Utc>>,
    pub files: i64,
    pub files_ready: i64,
}

/// Someone who works on a milestone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestonePerson {
    pub user: UserId,
    pub name: String,
    /// Given the whole milestone; otherwise only tasks of it.
    pub whole: bool,
}

/// What the project page shows per milestone beyond its plan and review state.
#[derive(Debug, Clone, Default)]
pub struct MilestoneExtras {
    pub comments: HashMap<Uuid, CommentCounts>,
    pub latest: HashMap<Uuid, LatestVersion>,
    pub people: HashMap<Uuid, Vec<MilestonePerson>>,
}

#[derive(sqlx::FromRow)]
struct ByMilestone<T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow>> {
    milestone_id: Uuid,
    #[sqlx(flatten)]
    row: T,
}

/// The extras of every milestone of `project`: three statements.
pub async fn milestone_extras(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<MilestoneExtras, sqlx::Error> {
    let comments: Vec<ByMilestone<CommentCounts>> = sqlx::query_as(&format!(
        "select c.milestone_id, count(*) filter (where {LIVE} and not ({FIX_DONE})) as open, \
                count(*) filter (where {LIVE} and not ({FIX_DONE}) and a.comment_id is null) as unassigned, \
                count(*) filter (where {LIVE} and ({FIX_DONE})) as done \
         from app.comments c left join app.comment_assignments a on a.comment_id = c.id \
         where c.project_id = $1 and c.side = 'client' and c.deleted_at is null \
         group by c.milestone_id"
    ))
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let latest: Vec<ByMilestone<LatestVersion>> = sqlx::query_as(
        "select v.milestone_id, v.id, v.number, v.client_number, v.kind = 'final' as is_final, \
                w.with_client, \
                case when w.with_client then coalesce(v.released_at, v.shared_at) end as given_at, \
                i.files, i.files_ready \
         from ( \
             select distinct on (milestone_id) * from app.versions \
             where project_id = $1 and deleted_at is null \
             order by milestone_id, number desc) v \
         cross join lateral ( \
             select v.visibility = 'shared' or v.released_at is not null as with_client) w \
         cross join lateral ( \
             select count(*) as files, \
                    count(*) filter (where f.status = 'ready' and f.deleted_at is null) \
                        as files_ready \
             from app.version_items vi join app.files f on f.id = vi.file_id \
             where vi.version_id = v.id) i",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let people: Vec<(Uuid, Uuid, String, bool)> = sqlx::query_as(
        "select w.milestone_id, u.id, u.display_name, bool_or(w.whole) \
         from ( \
             select milestone_id, user_id, true as whole from app.milestone_assignees \
             where project_id = $1 \
             union all \
             select milestone_id, assignee_user_id, false from app.tasks \
             where project_id = $1 and assignee_user_id is not null) w \
         join app.users u on u.id = w.user_id \
         group by w.milestone_id, u.id, u.display_name \
         order by w.milestone_id, bool_or(w.whole) desc, lower(u.display_name), u.id",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = MilestoneExtras {
        comments: comments
            .into_iter()
            .map(|c| (c.milestone_id, c.row))
            .collect(),
        latest: latest
            .into_iter()
            .map(|l| (l.milestone_id, l.row))
            .collect(),
        people: HashMap::new(),
    };
    for (milestone, user, name, whole) in people {
        out.people
            .entry(milestone)
            .or_default()
            .push(MilestonePerson {
                user: UserId(user),
                name,
                whole,
            });
    }
    Ok(out)
}
