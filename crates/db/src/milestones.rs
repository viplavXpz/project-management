//! Milestones: the per-project plan. Every write applies the planning rules of
//! `domain::planning` (locked agreed dates, what an edit does to a sent or confirmed plan) and
//! runs under a row lock on the project, so two edits cannot interleave around a plan state.
//!
//! The studio and client audiences have separate read types and queries: the client query never
//! selects the dates of internal milestones.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{
    EditEffect, MilestoneFacts, MilestoneKind, PlanStatus, WorkStatus, client_dates_in_order,
    milestone_edit_effect, structure_edit_effect,
};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

/// A milestone as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneRow {
    pub id: MilestoneId,
    pub project_id: ProjectId,
    pub position: i32,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    pub agreed_date: Option<NaiveDate>,
    pub completed_at: Option<DateTime<Utc>>,
    /// Dated by a template, not by a person yet: a plan is not sent while a client-facing
    /// milestone still has placeholder dates (`dates_not_set`).
    pub dates_placeholder: bool,
}

impl MilestoneRow {
    pub fn facts(&self) -> MilestoneFacts {
        MilestoneFacts {
            position: self.position,
            kind: self.kind,
            status: self.status,
            planned_start: self.planned_start,
            planned_end: self.planned_end,
            agreed_date: self.agreed_date,
            dates_placeholder: self.dates_placeholder,
        }
    }
}

/// A milestone as client users see it: name, kind and status for every milestone; dates only
/// for the client-facing ones (an internal milestone carries none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneClientRow {
    pub id: MilestoneId,
    pub position: i32,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub planned_start: Option<NaiveDate>,
    /// The agreed date once there is one, otherwise the planned end.
    pub due_date: Option<NaiveDate>,
    pub agreed: bool,
}

type Raw = (
    Uuid,
    Uuid,
    i32,
    String,
    String,
    String,
    NaiveDate,
    NaiveDate,
    Option<NaiveDate>,
    Option<DateTime<Utc>>,
    bool,
);

type ClientRaw = (
    Uuid,
    i32,
    String,
    String,
    String,
    Option<NaiveDate>,
    Option<NaiveDate>,
    bool,
);

const SELECT: &str = "select id, project_id, position, name, kind, status, planned_start, \
     planned_end, agreed_date, completed_at, dates_placeholder from app.milestones";

fn convert(raw: Raw) -> Option<MilestoneRow> {
    let (
        id,
        project,
        position,
        name,
        kind,
        status,
        planned_start,
        planned_end,
        agreed_date,
        completed_at,
        dates_placeholder,
    ) = raw;
    Some(MilestoneRow {
        id: MilestoneId(id),
        project_id: ProjectId(project),
        position,
        name,
        kind: MilestoneKind::parse(&kind)?,
        status: WorkStatus::parse(&status)?,
        planned_start,
        planned_end,
        agreed_date,
        completed_at,
        dates_placeholder,
    })
}

pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<MilestoneRow>, sqlx::Error> {
    let rows: Vec<Raw> =
        sqlx::query_as(&format!("{SELECT} where project_id = $1 order by position"))
            .bind(project.as_uuid())
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().filter_map(convert).collect())
}

pub async fn get(
    conn: &mut PgConnection,
    id: MilestoneId,
) -> Result<Option<MilestoneRow>, sqlx::Error> {
    let row: Option<Raw> = sqlx::query_as(&format!("{SELECT} where id = $1"))
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await?;
    Ok(row.and_then(convert))
}

pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<MilestoneClientRow>, sqlx::Error> {
    Ok(list_client_many(conn, &[project])
        .await?
        .remove(&project.as_uuid())
        .unwrap_or_default())
}

/// [`list_client`] for several projects: the same rules, the live read in one statement. A
/// project whose plan is being changed after it was sent (Draft, with a snapshot) is read from
/// its snapshot, one project at a time (`from_snapshot`); the other projects cost nothing extra.
pub async fn list_client_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<std::collections::HashMap<Uuid, Vec<MilestoneClientRow>>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let mut out: std::collections::HashMap<Uuid, Vec<MilestoneClientRow>> =
        std::collections::HashMap::new();
    // While a plan that was sent before is being changed (Draft), the client keeps seeing the
    // plan they were last sent: renames, removals and new milestones stay hidden until the next
    // send (review P-14). Work statuses and agreed dates are live: they are facts, not drafts.
    let drafts_sent: Vec<Uuid> = sqlx::query_scalar(
        "select p.id from app.projects p where p.id = any($1) and p.plan_status = 'draft'            and exists (select 1 from app.plan_snapshots s where s.project_id = p.id)",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    for id in &drafts_sent {
        if let Some((sent, sent_at)) = crate::plans::last_sent(conn, ProjectId(*id)).await? {
            out.insert(
                *id,
                from_snapshot(conn, ProjectId(*id), sent, sent_at).await?,
            );
        }
    }
    let live: Vec<Uuid> = ids
        .iter()
        .copied()
        .filter(|id| !out.contains_key(id))
        .collect();
    let rows: Vec<(Uuid, ClientRaw)> = sqlx::query(
        // A plan that was never sent is the studio's private draft: the client sees no
        // milestones at all. Once it has been sent, names and statuses show; dates show
        // for client-facing milestones only when agreed or when the plan is not a draft.
        "select m.project_id, m.id, m.position, m.name, m.kind, m.status,                 case when m.kind <> 'internal' and (m.agreed_date is not null or p.plan_status <> 'draft')                      then m.planned_start end,                 case when m.kind <> 'internal' and (m.agreed_date is not null or p.plan_status <> 'draft')                      then coalesce(m.agreed_date, m.planned_end) end,                 (m.kind <> 'internal' and m.agreed_date is not null and not m.dates_placeholder)          from app.milestones m join app.projects p on p.id = m.project_id          where m.project_id = any($1)            and (p.plan_status <> 'draft'                 or exists (select 1 from app.plan_snapshots s where s.project_id = p.id))          order by m.project_id, m.position",
    )
    .bind(&live)
    .try_map(|row: sqlx::postgres::PgRow| {
        use sqlx::Row;
        Ok((
            row.try_get::<Uuid, _>(0)?,
            (
                row.try_get(1)?,
                row.try_get(2)?,
                row.try_get(3)?,
                row.try_get(4)?,
                row.try_get(5)?,
                row.try_get(6)?,
                row.try_get(7)?,
                row.try_get(8)?,
            ),
        ))
    })
    .fetch_all(&mut *conn)
    .await?;
    for id in live {
        out.entry(id).or_default();
    }
    for (project, (id, position, name, kind, status, planned_start, due_date, agreed)) in rows {
        let (Some(kind), Some(status)) = (MilestoneKind::parse(&kind), WorkStatus::parse(&status))
        else {
            continue;
        };
        out.entry(project).or_default().push(MilestoneClientRow {
            id: MilestoneId(id),
            position,
            name,
            kind,
            status,
            planned_start,
            due_date,
            agreed,
        });
    }
    Ok(out)
}

/// The client's view of a plan being changed: the snapshot they were last sent, with live
/// statuses and agreed dates, and with what the client approved since (review P3-1): a removal
/// they approved is gone, a milestone they approved making internal shows as internal. Studio
/// drafts (renames, removals, new milestones) stay hidden until the next send (review P-14).
async fn from_snapshot(
    conn: &mut PgConnection,
    project: ProjectId,
    sent: Vec<crate::plans::PlanContentMilestone>,
    sent_at: DateTime<Utc>,
) -> Result<Vec<MilestoneClientRow>, sqlx::Error> {
    let live: Vec<(Uuid, String, String, String, Option<NaiveDate>)> = sqlx::query_as(
        "select id, name, kind, status, agreed_date from app.milestones where project_id = $1",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let approved: Vec<(Uuid, String)> = sqlx::query_as(
        "select milestone_ref, kind from app.date_change_requests \
         where project_id = $1 and status = 'approved' and kind in ('remove', 'make_internal') \
           and milestone_ref is not null and decided_at >= $2",
    )
    .bind(project.as_uuid())
    .bind(sent_at)
    .fetch_all(&mut *conn)
    .await?;
    let approved_as = |id: Option<Uuid>, kind: &str| {
        id.is_some_and(|id| approved.iter().any(|(m, k)| *m == id && k == kind))
    };
    Ok(sent
        .into_iter()
        .filter(|m| !approved_as(m.id, "remove"))
        .map(|mut m| {
            if approved_as(m.id, "make_internal") {
                m.kind = MilestoneKind::Internal;
            }
            // Snapshots from before ids were recorded match on name and kind.
            let found = live.iter().find(|(id, name, kind, _, _)| match m.id {
                Some(want) => *id == want,
                None => *name == m.name && *kind == m.kind.as_str(),
            });
            let client_facing = m.kind.client_facing();
            let agreed = found.and_then(|f| f.4).filter(|_| client_facing);
            MilestoneClientRow {
                id: MilestoneId(found.map(|f| f.0).or(m.id).unwrap_or_else(Uuid::now_v7)),
                position: m.position,
                name: m.name,
                kind: m.kind,
                status: found
                    .and_then(|f| WorkStatus::parse(&f.3))
                    .unwrap_or(m.status),
                planned_start: if client_facing { m.start } else { None },
                due_date: if client_facing {
                    agreed.or(m.due)
                } else {
                    None
                },
                agreed: agreed.is_some(),
            }
        })
        .collect())
}

#[derive(Debug, Clone)]
pub struct MilestoneInput<'a> {
    pub name: &'a str,
    pub kind: MilestoneKind,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
}

/// Fields to change. `agreed_date` is accepted only so the rules can refuse it (`date_locked`):
/// agreed dates move through approved date-change requests, never through an edit.
#[derive(Debug, Clone, Default)]
pub struct MilestonePatch<'a> {
    pub name: Option<&'a str>,
    pub kind: Option<MilestoneKind>,
    pub planned_start: Option<NaiveDate>,
    pub planned_end: Option<NaiveDate>,
    pub agreed_date: Option<Option<NaiveDate>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOutcome {
    /// Done; `plan_status` is the project's plan state after the edit (an edit can send a sent
    /// or confirmed plan back to Draft).
    Applied {
        plan_status: PlanStatus,
    },
    /// A rule refused it; the text is the API error code. Nothing was written.
    Refused(&'static str),
    NotFound,
}

/// Lock the project row and read its plan state; `None` when the caller cannot see the project.
///
/// Every planning write (milestones, tasks, assignees, statuses, templates, plans, date
/// changes) takes this lock **first**, before it touches any milestone or task row, so writes
/// on one project run one after another and can never lock rows in opposite orders.
/// `for no key update` still lets rows that merely reference the project (notes, flags,
/// audit) be inserted meanwhile.
pub(crate) async fn lock_project(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<PlanStatus>, sqlx::Error> {
    let status: Option<String> =
        sqlx::query_scalar("select plan_status from app.projects where id = $1 for no key update")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(status.map(|s| PlanStatus::parse(&s).unwrap_or(PlanStatus::Draft)))
}

/// [`lock_project`] for several projects, in id order (so two writes that lock the same
/// projects can never wait on each other). Projects the caller cannot see are skipped.
pub(crate) async fn lock_projects(
    conn: &mut PgConnection,
    projects: &[Uuid],
) -> Result<(), sqlx::Error> {
    let mut ids = projects.to_vec();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        lock_project(conn, ProjectId(id)).await?;
    }
    Ok(())
}

/// B23 (owner, 27 Dec 2026; round 7, 5.4): an edit that takes back the plan the client has
/// (`WithdrawsSentPlan`) or reopens one they confirmed (`ReopensPlan`) is the project's Lead's,
/// as sending the plan is (B16): anyone else is refused `plan_sent_lead_only`, before anything is
/// written. Every edit that leaves the client's plan alone, and every edit of a draft plan, stays
/// the team's. The Lead set is the database's own (`app.current_user_leads_project`).
pub(crate) async fn lead_only(
    conn: &mut PgConnection,
    project: ProjectId,
    effect: EditEffect,
) -> Result<Option<&'static str>, sqlx::Error> {
    if matches!(
        effect,
        EditEffect::WithdrawsSentPlan | EditEffect::ReopensPlan
    ) && !crate::project_people::caller_leads(conn, project).await?
    {
        return Ok(Some("plan_sent_lead_only"));
    }
    Ok(None)
}

/// Carry out what an edit does to the plan and return the plan state afterwards.
pub(crate) async fn apply_effect(
    conn: &mut PgConnection,
    project: ProjectId,
    plan: PlanStatus,
    effect: EditEffect,
    now: DateTime<Utc>,
) -> Result<PlanStatus, sqlx::Error> {
    match effect {
        EditEffect::WithdrawsSentPlan | EditEffect::ReopensPlan => {
            if effect == EditEffect::WithdrawsSentPlan {
                sqlx::query(
                    "update app.plan_snapshots set status = 'withdrawn' \
                     where project_id = $1 and status = 'sent'",
                )
                .bind(project.as_uuid())
                .execute(&mut *conn)
                .await?;
            }
            sqlx::query(
                "update app.projects set plan_status = 'draft', updated_at = $2 where id = $1",
            )
            .bind(project.as_uuid())
            .bind(now)
            .execute(conn)
            .await?;
            Ok(PlanStatus::Draft)
        }
        EditEffect::Free | EditEffect::Refused(_) => Ok(plan),
    }
}

/// Run `f` while the in-transaction permission to change agreed dates is declared, and revoke
/// it again straight afterwards (see `app.guard_agreed_date`).
pub(crate) async fn allowing_agreed_change<T>(
    conn: &mut PgConnection,
    f: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
) -> Result<T, sqlx::Error> {
    // Re-entrant: put back whatever was set before, so a nested use does not close an outer one.
    let before: String =
        sqlx::query_scalar("select coalesce(current_setting('app.allow_agreed_change', true), '')")
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *conn)
        .await?;
    // On an error the caller rolls the transaction back (which ends the setting too), and the
    // transaction may be aborted: keep the original error rather than the failed reset's.
    let value = f(&mut *conn).await?;
    sqlx::query("select set_config('app.allow_agreed_change', $1, true)")
        .bind(before)
        .execute(&mut *conn)
        .await?;
    Ok(value)
}

/// Append a milestone to the project. The id is minted by the caller so it can answer with it.
pub async fn create(
    conn: &mut PgConnection,
    project: ProjectId,
    id: MilestoneId,
    input: &MilestoneInput<'_>,
    now: DateTime<Utc>,
) -> Result<EditOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(EditOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if input.planned_start > input.planned_end {
        return Ok(EditOutcome::Refused("bad_dates"));
    }
    if input.kind == MilestoneKind::Delivery {
        let has_delivery: bool = sqlx::query_scalar(
            "select exists (select 1 from app.milestones where project_id = $1 and kind = 'delivery')",
        )
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if has_delivery {
            return Ok(EditOutcome::Refused("delivery_exists"));
        }
    }
    let effect = structure_edit_effect(plan, input.kind);
    if let Some(code) = lead_only(conn, project, effect).await? {
        return Ok(EditOutcome::Refused(code));
    }
    let last: Option<i32> =
        sqlx::query_scalar("select max(position) from app.milestones where project_id = $1")
            .bind(project.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let added = MilestoneFacts {
        position: last.map_or(0, |p| p + 1),
        kind: input.kind,
        status: WorkStatus::NotStarted,
        planned_start: input.planned_start,
        planned_end: input.planned_end,
        agreed_date: None,
        dates_placeholder: false,
    };
    // CLIENT-13: added last, a client milestone can sit after one the client is asked to move to a
    // later date, which could then not be approved. It then goes to the latest place that leaves
    // every waiting request approvable (just before the Delivery, say); with none it is refused.
    let mut position = added.position;
    if strands_moves(conn, project, |m| m.facts(), Some(added)).await? {
        let mut places: Vec<i32> = list_studio(conn, project)
            .await?
            .iter()
            .filter(|m| m.kind.client_facing())
            .map(|m| m.position)
            .collect();
        places.sort_unstable_by(|a, b| b.cmp(a));
        let mut found = None;
        for at in places {
            let shifted = |m: &MilestoneRow| {
                let mut facts = m.facts();
                if facts.position >= at {
                    facts.position += 1;
                }
                facts
            };
            let here = MilestoneFacts {
                position: at,
                ..added
            };
            if !strands_moves(conn, project, shifted, Some(here)).await? {
                found = Some(at);
                break;
            }
        }
        let Some(at) = found else {
            return Ok(EditOutcome::Refused("strands_request"));
        };
        position = at;
        sqlx::query(
            "update app.milestones set position = position + 1 where project_id = $1 and position >= $2",
        )
        .bind(project.as_uuid())
        .bind(position)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "insert into app.milestones (id, studio_id, project_id, position, name, kind, planned_start, planned_end) \
         values ($6, app.current_studio_id(), $1, $7, $2, $3, $4, $5)",
    )
    .bind(project.as_uuid())
    .bind(input.name)
    .bind(input.kind.as_str())
    .bind(input.planned_start)
    .bind(input.planned_end)
    .bind(id.as_uuid())
    .bind(position)
    .execute(&mut *conn)
    .await?;
    let plan_status = apply_effect(conn, project, plan, effect, now).await?;
    Ok(EditOutcome::Applied { plan_status })
}

pub async fn update(
    conn: &mut PgConnection,
    id: MilestoneId,
    patch: &MilestonePatch<'_>,
    now: DateTime<Utc>,
) -> Result<EditOutcome, sqlx::Error> {
    update_returning(conn, id, patch, now)
        .await
        .map(|(out, _)| out)
}

/// The milestone as it was before an edit and as it is after it (for the audit trail).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub before: MilestoneRow,
    pub after: MilestoneRow,
}

/// [`update`], also answering the row before and after the edit when it was applied.
pub async fn update_returning(
    conn: &mut PgConnection,
    id: MilestoneId,
    patch: &MilestonePatch<'_>,
    now: DateTime<Utc>,
) -> Result<(EditOutcome, Option<Change>), sqlx::Error> {
    update_expecting(conn, id, patch, None, now).await
}

/// [`update_returning`] that first checks the planned dates the editor saw (RACE-2):
/// `expected` = `(planned_start, planned_end)` as they were on the page. When the milestone's
/// dates are no longer those (a schedule drag or another Lead saved meanwhile), nothing is
/// written and it is refused with `milestone_changed` (the API answers `409`).
///
/// CLIENT-13: an edit that would leave a pending date-change request un-approvable (its
/// planned end past the new date the client is asked to agree) is refused with
/// `request_pending`: withdraw the request first, or ask for a later date.
pub async fn update_expecting(
    conn: &mut PgConnection,
    id: MilestoneId,
    patch: &MilestonePatch<'_>,
    expected: Option<(NaiveDate, NaiveDate)>,
    now: DateTime<Utc>,
) -> Result<(EditOutcome, Option<Change>), sqlx::Error> {
    let Some(before) = get(conn, id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    let Some(plan) = lock_project(conn, before.project_id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    let now = crate::history::after_lock(conn, before.project_id, now).await?;
    // Re-read under the lock so the rule sees the row as it now is.
    let Some(before) = get(conn, id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    if let Some(seen) = expected
        && seen != (before.planned_start, before.planned_end)
    {
        return Ok((EditOutcome::Refused("milestone_changed"), None));
    }
    // Agreed dates never change through an edit, whatever else the edit does (a kind change
    // returns before the date rules run, so refuse it here, before anything is written).
    if let Some(agreed) = patch.agreed_date
        && agreed != before.agreed_date
    {
        return Ok((EditOutcome::Refused("date_locked"), None));
    }
    let mut after = before.clone();
    if let Some(name) = patch.name {
        after.name = name.to_string();
    }
    if let Some(kind) = patch.kind {
        after.kind = kind;
    }
    if let Some(start) = patch.planned_start {
        after.planned_start = start;
    }
    if let Some(end) = patch.planned_end {
        after.planned_end = end;
    }
    if let Some(agreed) = patch.agreed_date {
        after.agreed_date = agreed;
    }
    let mut effect = milestone_edit_effect(plan, &before.facts(), &after.facts());
    if let EditEffect::Refused(code) = effect {
        return Ok((EditOutcome::Refused(code), None));
    }
    // Tasks lie inside their milestone's planned dates: an edit that would leave one outside
    // is refused (it would strand the task, which then could not be edited).
    if (after.planned_start != before.planned_start || after.planned_end != before.planned_end)
        && after.planned_start <= after.planned_end
    {
        let strands: bool = sqlx::query_scalar(
            "select exists (select 1 from app.tasks where milestone_id = $1 \
                 and (planned_start < $2 or planned_end > $3))",
        )
        .bind(id.as_uuid())
        .bind(after.planned_start)
        .bind(after.planned_end)
        .fetch_one(&mut *conn)
        .await?;
        if strands {
            return Ok((EditOutcome::Refused("tasks_outside_milestone"), None));
        }
    }
    // CLIENT-13: a pending move must stay approvable (`decide` refuses a planned end past the
    // new date with `planned_end_after_new_date`, which the client cannot fix).
    if after.planned_end != before.planned_end
        && strands_request(conn, id, after.planned_end).await?
    {
        return Ok((EditOutcome::Refused("request_pending"), None));
    }
    // ... and so must the pending moves of the other milestones.
    if strands_moves(
        conn,
        before.project_id,
        |m| {
            if m.id == id { after.facts() } else { m.facts() }
        },
        None,
    )
    .await?
    {
        return Ok((EditOutcome::Refused("strands_request"), None));
    }
    // A client-facing milestone's name is part of what a sent plan shows.
    if effect == EditEffect::Free
        && plan == PlanStatus::Sent
        && after.kind.client_facing()
        && after.name != before.name
    {
        effect = EditEffect::WithdrawsSentPlan;
    }
    if let Some(code) = lead_only(conn, before.project_id, effect).await? {
        return Ok((EditOutcome::Refused(code), None));
    }
    // A milestone with an agreed date never stops being client-facing through an edit (the rules
    // refuse it: that takes a client-approved change request), so the agreed date is never
    // written here. Becoming client-facing starts without an agreed date; confirmation sets it.
    // Setting a milestone's dates (even to the same days) makes them real, not placeholders.
    if patch.planned_start.is_some() || patch.planned_end.is_some() {
        after.dates_placeholder = false;
    }
    sqlx::query(
        "update app.milestones set name = $2, kind = $3, planned_start = $4, planned_end = $5,                 dates_placeholder = $6 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(&after.name)
    .bind(after.kind.as_str())
    .bind(after.planned_start)
    .bind(after.planned_end)
    .bind(after.dates_placeholder)
    .execute(&mut *conn)
    .await?;
    let plan_status = apply_effect(conn, before.project_id, plan, effect, now).await?;
    Ok((
        EditOutcome::Applied { plan_status },
        Some(Change { before, after }),
    ))
}

/// Whether changing the project's milestones to `change(row)` (and adding `added`) would leave a
/// pending move of **any** milestone un-approvable, because the dates of the client's milestones
/// would no longer be in order around it (CLIENT-13). The caller holds the project lock and
/// refuses with `strands_request` before it writes.
pub(crate) async fn strands_moves(
    conn: &mut PgConnection,
    project: ProjectId,
    change: impl Fn(&MilestoneRow) -> MilestoneFacts,
    added: Option<MilestoneFacts>,
) -> Result<bool, sqlx::Error> {
    let asked: Vec<(Uuid, NaiveDate)> = sqlx::query_as(
        "select milestone_id, to_date from app.date_change_requests \
         where project_id = $1 and status = 'pending' and kind = 'move' \
           and milestone_id is not null and to_date is not null",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    if asked.is_empty() {
        return Ok(false);
    }
    let rows = list_studio(conn, project).await?;
    let before: Vec<MilestoneFacts> = rows.iter().map(|m| m.facts()).collect();
    let mut after: Vec<MilestoneFacts> = rows.iter().map(&change).collect();
    let moves: Vec<(i32, i32, NaiveDate)> = asked
        .into_iter()
        .filter_map(|(id, to)| {
            let i = rows.iter().position(|m| m.id.as_uuid() == id)?;
            Some((before[i].position, after[i].position, to))
        })
        .collect();
    after.extend(added);
    Ok(domain::planning::strands_pending_move(
        &before, &after, &moves,
    ))
}

/// Whether a planned end on `end` would leave the milestone's pending move un-approvable
/// (CLIENT-13): the client is asked to agree an earlier date than the work would end.
pub(crate) async fn strands_request(
    conn: &mut PgConnection,
    id: MilestoneId,
    end: NaiveDate,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.date_change_requests \
             where milestone_id = $1 and status = 'pending' and kind = 'move' and to_date < $2)",
    )
    .bind(id.as_uuid())
    .bind(end)
    .fetch_one(conn)
    .await
}

pub async fn delete(
    conn: &mut PgConnection,
    id: MilestoneId,
    now: DateTime<Utc>,
) -> Result<EditOutcome, sqlx::Error> {
    delete_returning(conn, id, now).await.map(|(out, _)| out)
}

/// [`delete`], also answering the row that was deleted.
pub async fn delete_returning(
    conn: &mut PgConnection,
    id: MilestoneId,
    now: DateTime<Utc>,
) -> Result<(EditOutcome, Option<MilestoneRow>), sqlx::Error> {
    let Some(found) = get(conn, id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    let Some(plan) = lock_project(conn, found.project_id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    let now = crate::history::after_lock(conn, found.project_id, now).await?;
    // Re-read under the lock so the rules see the row as it now is.
    let Some(found) = get(conn, id).await? else {
        return Ok((EditOutcome::NotFound, None));
    };
    if found.kind == MilestoneKind::Delivery {
        return Ok((EditOutcome::Refused("delivery_required"), None));
    }
    // A milestone whose date the client agreed is removed only with their approval (a `remove`
    // change request), never directly.
    if found.agreed_date.is_some() {
        return Ok((EditOutcome::Refused("date_locked"), None));
    }
    let effect = structure_edit_effect(plan, found.kind);
    if let Some(code) = lead_only(conn, found.project_id, effect).await? {
        return Ok((EditOutcome::Refused(code), None));
    }
    // Its assignees (whole-milestone and on its tasks) go with it; whoever has no assignment
    // left on the project loses access (review S3-1).
    let people = people_of(conn, id).await?;
    // Versions and slots (Plan 3) keep their milestone: history survives (D21).
    if !delete_unless_media(conn, id).await? {
        return Ok((EditOutcome::Refused("has_versions"), None));
    }
    let by: Option<Uuid> = sqlx::query_scalar("select app.current_user_id()")
        .fetch_one(&mut *conn)
        .await?;
    release_people(conn, found.project_id, &people, by.map(UserId), now).await?;
    let plan_status = apply_effect(conn, found.project_id, plan, effect, now).await?;
    Ok((EditOutcome::Applied { plan_status }, Some(found)))
}

/// Delete the milestone row unless media holds it; `false` (nothing deleted) when a version or
/// a slot references it. The foreign keys from media rows are RESTRICT (SQLSTATE `23001`) and
/// see every row, including soft-deleted versions and versions a client cannot see, so the
/// delete itself is the check; it runs in a savepoint so the refusal leaves the transaction
/// usable. The caller holds the project lock.
pub(crate) async fn delete_unless_media(
    conn: &mut PgConnection,
    id: MilestoneId,
) -> Result<bool, sqlx::Error> {
    let mut savepoint = conn.begin().await?;
    let deleted = sqlx::query("delete from app.milestones where id = $1")
        .bind(id.as_uuid())
        .execute(&mut *savepoint)
        .await;
    match deleted {
        Ok(_) => {
            savepoint.commit().await?;
            Ok(true)
        }
        Err(err) => {
            savepoint.rollback().await?;
            if crate::versions::sqlstate_is(&err, "23001") {
                Ok(false)
            } else {
                Err(err)
            }
        }
    }
}

/// Whether media (a version, soft-deleted or not, or a slot) holds the milestone: a delete
/// attempted in a savepoint and always rolled back (see [`delete_unless_media`]). Any other
/// failure of the attempt answers `false`; the real delete re-checks.
pub(crate) async fn has_media(
    conn: &mut PgConnection,
    id: MilestoneId,
) -> Result<bool, sqlx::Error> {
    allowing_agreed_change(conn, async |c| {
        let mut savepoint = c.begin().await?;
        let attempt = sqlx::query("delete from app.milestones where id = $1")
            .bind(id.as_uuid())
            .execute(&mut *savepoint)
            .await;
        savepoint.rollback().await?;
        Ok(matches!(attempt, Err(ref err) if crate::versions::sqlstate_is(err, "23001")))
    })
    .await
}

/// Everyone assigned to the milestone, as a whole-milestone assignee or on one of its tasks
/// (through `app.milestone_people`, so it also works in the client's context while it approves
/// a removal). The caller holds the project lock.
pub(crate) async fn people_of(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("select app.milestone_people($1)")
        .bind(milestone.as_uuid())
        .fetch_all(conn)
        .await
}

/// [`crate::project_people::release_if_unassigned`] for several people after their milestone
/// went (through `app.release_or_keep_unassigned`, which also works in the client's context while
/// it approves a removal). Each ended membership is audited as `project_member.released`, each
/// person kept on as a guest for their open review work as `project_member.guest_added`. Whoever
/// is removed also loses the comments still given to them there, inside the definer (audit 23
/// Dec, round 5, 6.3), as [`crate::project_people::remove_studio_member`] does.
pub(crate) async fn release_people(
    conn: &mut PgConnection,
    project: ProjectId,
    people: &[Uuid],
    by: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if people.is_empty() {
        return Ok(());
    }
    // Audit 23 Dec, round 3: the project's creator and contact lead it and stay (3.1). The
    // database function keeps them too (round 4, 7.1): a client approving a removal cannot see
    // the studio's memberships, so this filter matches nobody for them and is a second guard.
    let people: Vec<Uuid> = sqlx::query_scalar(&format!(
        "select u from unnest($2::uuid[]) u where not exists ( \
           select 1 from app.project_members pm where pm.project_id = $1 and pm.user_id = u \
           and {})",
        crate::project_people::LEADS_IT
    ))
    .bind(project.as_uuid())
    .bind(people)
    .fetch_all(&mut *conn)
    .await?;
    // Someone whose review work is still open (`app.keeps_as_guest`) stays as a guest (round 3,
    // 3.2), decided inside the definer for the same reason (round 4, 7.1). Where the caller may
    // not change memberships, it changes nothing.
    let outcome: Vec<(Uuid, bool)> = sqlx::query_as(
        "select person, kept from app.release_or_keep_unassigned($1, $2, $3) \
         order by kept desc, person",
    )
    .bind(project.as_uuid())
    .bind(&people)
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    for (user, kept) in outcome {
        let (action, reason) = if kept {
            ("project_member.guest_added", "review_work_open")
        } else {
            ("project_member.released", "no_assignments_left")
        };
        crate::audit::record(
            conn,
            crate::audit::AuditEntry {
                actor: by,
                preview_of: None,
                action,
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: serde_json::json!({ "user": user, "reason": reason }),
                at: now,
            },
        )
        .await?;
    }
    Ok(())
}

/// Put the milestones in the given order. `ordered` must name every milestone of the project
/// exactly once (`bad_order` otherwise).
pub async fn reorder(
    conn: &mut PgConnection,
    project: ProjectId,
    ordered: &[MilestoneId],
    now: DateTime<Utc>,
) -> Result<EditOutcome, sqlx::Error> {
    let Some(plan) = lock_project(conn, project).await? else {
        return Ok(EditOutcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let current = list_studio(conn, project).await?;
    let mut wanted: Vec<Uuid> = ordered.iter().map(|m| m.as_uuid()).collect();
    let mut have: Vec<Uuid> = current.iter().map(|m| m.id.as_uuid()).collect();
    wanted.sort_unstable();
    have.sort_unstable();
    if wanted != have {
        return Ok(EditOutcome::Refused("bad_order"));
    }
    let mut effect = EditEffect::Free;
    for (new_position, id) in (0_i32..).zip(ordered) {
        let Some(row) = current.iter().find(|m| m.id == *id) else {
            continue;
        };
        let mut after = row.facts();
        after.position = new_position;
        match milestone_edit_effect(plan, &row.facts(), &after) {
            EditEffect::Refused(code) => return Ok(EditOutcome::Refused(code)),
            EditEffect::Free => {}
            other => effect = other,
        }
    }
    if let Some(code) = lead_only(conn, project, effect).await? {
        return Ok(EditOutcome::Refused(code));
    }
    // Once the client has a plan, its client-facing milestones stay in order of their due dates
    // (review P3-5): a reorder that breaks it is refused, as a send would be.
    if plan != PlanStatus::Draft {
        let moved: Vec<MilestoneFacts> = (0_i32..)
            .zip(ordered)
            .filter_map(|(new_position, id)| {
                current
                    .iter()
                    .find(|m| m.id == *id)
                    .map(|m| MilestoneFacts {
                        position: new_position,
                        ..m.facts()
                    })
            })
            .collect();
        if !client_dates_in_order(&moved) {
            return Ok(EditOutcome::Refused("dates_out_of_order"));
        }
    }
    // CLIENT-13: nor may it leave a pending move without its place in the order (a draft plan too:
    // a request can wait while a confirmed plan is being changed).
    let place = |m: &MilestoneRow| MilestoneFacts {
        position: (0_i32..)
            .zip(ordered)
            .find(|(_, id)| **id == m.id)
            .map_or(m.position, |(p, _)| p),
        ..m.facts()
    };
    if strands_moves(conn, project, place, None).await? {
        return Ok(EditOutcome::Refused("strands_request"));
    }
    for (new_position, id) in (0_i32..).zip(ordered) {
        sqlx::query("update app.milestones set position = $2 where id = $1")
            .bind(id.as_uuid())
            .bind(new_position)
            .execute(&mut *conn)
            .await?;
    }
    let plan_status = apply_effect(conn, project, plan, effect, now).await?;
    Ok(EditOutcome::Applied { plan_status })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusOutcome {
    Applied,
    NotFound,
    /// A milestone split into tasks is done when its tasks are (`has_tasks`); the delivery is
    /// not done before the client confirmed a plan (`plan_not_confirmed`), and only a release
    /// finishes it (`delivery_by_release`, SPEC-1).
    Refused(&'static str),
}

/// Write a status (and `completed_at`; finishing the Delivery milestone also stamps the project
/// as delivered). Early finishing needs no approval, so no date rule applies here.
///
/// Writing the status a milestone already has changes nothing: `completed_at` keeps the time
/// it was first finished (until it is reopened). Returns whether the status changed.
pub(crate) async fn write_status(
    conn: &mut PgConnection,
    id: MilestoneId,
    status: WorkStatus,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let done = status == WorkStatus::Done;
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "update app.milestones set status = $2, \
                completed_at = case when $3 then coalesce(completed_at, $4) end \
         where id = $1 and status <> $2 returning project_id, kind",
    )
    .bind(id.as_uuid())
    .bind(status.as_str())
    .bind(done)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((project, kind)) = row else {
        return Ok(false);
    };
    if kind == MilestoneKind::Delivery.as_str() {
        sqlx::query(
            "update app.projects set delivered_at = case when $2 then coalesce(delivered_at, $3) end, \
                    updated_at = $3 where id = $1",
        )
        .bind(project)
        .bind(done)
        .bind(now)
        .execute(conn)
        .await?;
    }
    Ok(true)
}

/// Whether finishing this milestone would deliver a project whose plan the client never
/// confirmed (review B2-7: Delivered needs a plan confirmed at least once).
pub(crate) async fn delivers_unconfirmed(
    conn: &mut PgConnection,
    milestone: &MilestoneRow,
) -> Result<bool, sqlx::Error> {
    if milestone.kind != MilestoneKind::Delivery {
        return Ok(false);
    }
    Ok(!crate::plans::ever_confirmed(conn, milestone.project_id).await?)
}

pub async fn set_status(
    conn: &mut PgConnection,
    id: MilestoneId,
    status: WorkStatus,
    now: DateTime<Utc>,
) -> Result<StatusOutcome, sqlx::Error> {
    let Some(found) = get(conn, id).await? else {
        return Ok(StatusOutcome::NotFound);
    };
    // Plan 4 D18: a review milestone's status follows the review, with or without portal
    // versions (`review_status_automatic`; the database refuses it too).
    if let Err(code) = domain::review::manual_status_allowed(found.kind) {
        return Ok(StatusOutcome::Refused(code));
    }
    if lock_project(conn, found.project_id).await?.is_none() {
        return Ok(StatusOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, found.project_id, now).await?;
    // SPEC-1: re-read under the lock; the Delivery milestone is finished only by a release.
    let Some(found) = get(conn, id).await? else {
        return Ok(StatusOutcome::NotFound);
    };
    if let Err(code) = domain::review::manual_status_change(found.kind, found.status, status) {
        return Ok(StatusOutcome::Refused(code));
    }
    if status == WorkStatus::Done && delivers_unconfirmed(conn, &found).await? {
        return Ok(StatusOutcome::Refused("plan_not_confirmed"));
    }
    let tasks: i64 = sqlx::query_scalar("select count(*) from app.tasks where milestone_id = $1")
        .bind(id.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    if tasks > 0 {
        return Ok(StatusOutcome::Refused("has_tasks"));
    }
    write_status(conn, id, status, now).await?;
    Ok(StatusOutcome::Applied)
}

/// Reopen a completed review (Plan 4 D18): a Lead (`version.share`, checked by the caller)
/// moves a review milestone from Done back to In progress with a reason (1–500 characters,
/// `note_required | note_too_long`). The approvals stay (D17). Refused with
/// `review_not_complete` unless the milestone is a review milestone that is Done.
///
/// Under the project lock: the reopen columns are written first (the history row checks them),
/// then the client-safe history row (`review_reopened` with the milestone's name and the reason:
/// the client reads it, like a withdrawal reason), then the status through `review_core::apply_review_status`, and the
/// audit entry `review.reopened` with the reason and before/after.
pub async fn reopen_review(
    conn: &mut PgConnection,
    id: MilestoneId,
    reason: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<crate::versions::Outcome<()>, sqlx::Error> {
    use crate::versions::Outcome;
    let Some(found) = get(conn, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let project = found.project_id;
    let Some(locked) = crate::versions::lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    // Fix round A (C-6): an archived project's reviews stay as they are.
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let row: Option<(String, String, String)> =
        sqlx::query_as("select kind, status, name from app.milestones where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((kind, status, name)) = row else {
        return Ok(Outcome::NotFound);
    };
    if kind != MilestoneKind::Review.as_str() || status != WorkStatus::Done.as_str() {
        return Ok(Outcome::Refused("review_not_complete"));
    }
    let reason = match domain::review::validate_note(reason) {
        Ok(r) => r,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    sqlx::query(
        "update app.milestones set review_reopened_at = $2, review_reopen_reason = $3          where id = $1",
    )
    .bind(id.as_uuid())
    .bind(now)
    .bind(&reason)
    .execute(&mut *conn)
    .await?;
    crate::history::append(
        conn,
        project,
        &crate::history::NewHistory {
            kind: crate::history::HistoryKind::ReviewReopened,
            actor_side: domain::principal::Side::Studio,
            actor: by,
            on_behalf: None,
            subject: id.as_uuid(),
            happened_on: domain::planning::today_ist(now),
            facts: serde_json::json!({ "milestone_name": name, "reason": reason }),
        },
        now,
    )
    .await?;
    let after = crate::review_core::apply_review_status(
        conn,
        id,
        domain::review::ReviewEvent::Reopened,
        by,
        now,
    )
    .await?;
    crate::audit::record(
        conn,
        crate::versions::audit_entry(
            by,
            "review.reopened",
            "milestone",
            id.as_uuid(),
            serde_json::json!({
                "project": project,
                "reason": reason,
                "before": { "status": status },
                "after": { "status": after.unwrap_or(WorkStatus::Done).as_str() },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignOutcome {
    Applied,
    NotFound,
    /// STUDIO-2: the change ends these people's access to the project (their last assignment
    /// on it goes); nothing was written. Ask, then save again with consent.
    AccessEnds(Vec<UserId>),
    /// Someone named is not an active studio user (`invalid_assignee`).
    Refused(&'static str),
}

/// Whether every id is an active studio user.
pub(crate) async fn all_active_studio_users(
    conn: &mut PgConnection,
    users: &[Uuid],
) -> Result<bool, sqlx::Error> {
    if users.is_empty() {
        return Ok(true);
    }
    let found: i64 = sqlx::query_scalar(
        "select count(distinct id) from app.users \
         where id = any($1) and side = 'studio' and status <> 'deactivated'",
    )
    .bind(users)
    .fetch_one(conn)
    .await?;
    let mut distinct = users.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    Ok(usize::try_from(found).unwrap_or(0) == distinct.len())
}

/// Make `user` an active studio member of the project (what gives an Assigned-scope person
/// access). An existing client membership is never touched: only studio users get here. A guest
/// (on the project only to QC a draft, or for work passed on to them) given real work here becomes
/// a full member: their role's rights, no longer a freelancer's (audit 23 Dec, round 2, 3.4). When
/// that work goes while their review work is still open, they are a guest again
/// ([`crate::project_people::release_if_unassigned`]).
pub(crate) async fn ensure_member(
    conn: &mut PgConnection,
    project: ProjectId,
    user: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status) \
         values ($1, $2, app.current_studio_id(), null, 'active') \
         on conflict (project_id, user_id) do update set status = 'active', guest = false \
         where pm.role_id is null and (pm.status <> 'active' or pm.guest)",
    )
    .bind(project.as_uuid())
    .bind(user)
    .execute(conn)
    .await?;
    Ok(())
}

/// Remove the milestone's whole-milestone assignees, except those in `keep`, and return who was
/// removed. Every removal of milestone assignees goes through here (replacing the list,
/// splitting the milestone into tasks), so whatever must follow a removed assignment (such as
/// ending project access with the person's last assignment) has one place to hook in.
/// The caller holds the project lock.
pub(crate) async fn remove_milestone_assignees(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    keep: &[Uuid],
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "delete from app.milestone_assignees where milestone_id = $1 and user_id <> all($2) \
         returning user_id",
    )
    .bind(milestone.as_uuid())
    .bind(keep)
    .fetch_all(conn)
    .await
}

/// Replace the milestone's assigned artists. Each becomes a project member; someone taken off
/// who has no other assignment on the project loses their membership
/// ([`crate::project_people::release_if_unassigned`], review P-4).
///
/// Only people being added are checked (`today` is the studio-local date): someone already
/// assigned stays valid in the list even if their freelancer access has since ended, so the
/// rest of the milestone can still be edited (review F-11).
pub async fn set_assignees(
    conn: &mut PgConnection,
    id: MilestoneId,
    users: &[UserId],
    today: NaiveDate,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<AssignOutcome, sqlx::Error> {
    set_assignees_consented(conn, id, users, true, today, by, now).await
}

/// [`set_assignees`] that asks first when the change ends someone's access (STUDIO-2, the
/// schedule's QA-2 consent): without `ends_access_ok`, a list that takes away a person's last
/// assignment on the project (an assignment-only member) is refused with
/// [`AssignOutcome::AccessEnds`] naming them, and nothing is written.
pub async fn set_assignees_consented(
    conn: &mut PgConnection,
    id: MilestoneId,
    users: &[UserId],
    ends_access_ok: bool,
    today: NaiveDate,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<AssignOutcome, sqlx::Error> {
    let Some(found) = get(conn, id).await? else {
        return Ok(AssignOutcome::NotFound);
    };
    // Two saves of the list at once must not merge: the later one replaces the earlier whole.
    if lock_project(conn, found.project_id).await?.is_none() {
        return Ok(AssignOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, found.project_id, now).await?;
    let ids: Vec<Uuid> = users.iter().map(|u| u.as_uuid()).collect();
    let current: Vec<Uuid> =
        sqlx::query_scalar("select user_id from app.milestone_assignees where milestone_id = $1")
            .bind(id.as_uuid())
            .fetch_all(&mut *conn)
            .await?;
    let added: Vec<Uuid> = ids
        .iter()
        .copied()
        .filter(|u| !current.contains(u))
        .collect();
    if !crate::project_people::all_assignable(conn, &added, today).await? {
        return Ok(AssignOutcome::Refused("invalid_assignee"));
    }
    if !ends_access_ok {
        let leaving: Vec<Uuid> = current
            .iter()
            .copied()
            .filter(|u| !ids.contains(u))
            .collect();
        let ending: Vec<Uuid> = sqlx::query_scalar(&format!(
            "select pm.user_id from app.project_members pm \
             where pm.project_id = $1 and pm.user_id = any($2) \
             and pm.role_id is null and pm.status = 'active' \
             and not exists (select 1 from app.milestone_assignees a \
             where a.project_id = $1 and a.user_id = pm.user_id \
             and a.milestone_id <> $3) \
             and not exists (select 1 from app.tasks t \
             where t.project_id = $1 and t.assignee_user_id = pm.user_id) \
             and not app.keeps_as_guest($1, pm.user_id) \
             and not {} and not {} order by pm.user_id",
            crate::project_people::REACHES_ALL,
            crate::project_people::LEADS_IT
        ))
        .bind(found.project_id.as_uuid())
        .bind(&leaving)
        .bind(id.as_uuid())
        .fetch_all(&mut *conn)
        .await?;
        // Only the project's Lead takes a colleague off (B16): for anyone else a colleague stays
        // on as they are, so only the caller's own access can end and only they are named.
        let ending: Vec<Uuid> =
            if crate::project_people::caller_leads(conn, found.project_id).await? {
                ending
            } else {
                ending.into_iter().filter(|u| *u == by.as_uuid()).collect()
            };
        if !ending.is_empty() {
            return Ok(AssignOutcome::AccessEnds(
                ending.into_iter().map(UserId).collect(),
            ));
        }
    }
    let removed = remove_milestone_assignees(conn, id, &ids).await?;
    for gone in removed {
        crate::project_people::release_if_unassigned(conn, found.project_id, UserId(gone), by, now)
            .await?;
    }
    for user in &ids {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             values ($1, $2, app.current_studio_id(), $3) on conflict do nothing",
        )
        .bind(id.as_uuid())
        .bind(user)
        .bind(found.project_id.as_uuid())
        .execute(&mut *conn)
        .await?;
        ensure_member(conn, found.project_id, *user).await?;
    }
    Ok(AssignOutcome::Applied)
}

/// `(milestone, user, display name)` for every assignee of the project's milestones.
pub async fn list_assignees(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<(MilestoneId, UserId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select a.milestone_id, a.user_id, u.display_name \
         from app.milestone_assignees a join app.users u on u.id = a.user_id \
         where a.project_id = $1 order by u.display_name, u.id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(m, u, n)| (MilestoneId(m), UserId(u), n))
        .collect())
}
