//! The whole plan table saved at once (UX redesign S3).
//!
//! `PUT /api/projects/{id}/plan/table` (`milestone.edit`; `task.assign` too when a row names
//! people): names, kinds, dates, people, order, new and removed milestones in **one
//! transaction**. Every change goes through the same function as its own endpoint
//! (`db::milestones`), so the rules are the same: agreed dates stay locked, an edit of a sent plan
//! withdraws it, tasks stay inside their milestone, a pending date request stays answerable, media
//! keeps its milestone. All or nothing: a refused row leaves the plan as it was and is named
//! (`{"error": <code>, "row": <index>, "milestone_id": <id>}`).
//!
//! - `rows` is the table in its new order and names every milestone that stays; `remove` names
//!   the ones that go. A milestone in neither (someone added it meanwhile), or one that is gone:
//!   `409 plan_changed`. Nothing disappears by being left out.
//! - A field left out of an existing row stays as it is. `expected` is the planned dates the page
//!   showed (`409 milestone_changed`, as on the single edit).
//! - A change that ends someone's access to the project asks first: `409 access_ends` with the
//!   people (STUDIO-2), then the same request with `accept_access_ends`. Moving a person from one
//!   milestone to another in the same save ends nothing.

use std::collections::HashSet;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    routing::put,
};
use chrono::{DateTime, NaiveDate, Utc};
use db::audit::record;
use db::milestones::{AssignOutcome, EditOutcome, MilestoneInput, MilestonePatch, MilestoneRow};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{MilestoneKind, PlanStatus, today_ist};
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::{
        AccessEnds, ExpectedDates, MAX_ASSIGNEES, ask_first, audit, before_access, clean_name,
        values,
    },
    scope::{check_dates, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/plan/table", put(save))
}

/// The most rows one table holds.
const MAX_ROWS: usize = 100;

/// One milestone of the table.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanTableRow {
    /// Left out: a new milestone (then `name`, `kind` and both dates are needed).
    pub id: Option<Uuid>,
    pub name: Option<String>,
    pub kind: Option<MilestoneKind>,
    pub planned_start: Option<NaiveDate>,
    pub planned_end: Option<NaiveDate>,
    /// The people on the whole milestone, replacing the list; left out: unchanged.
    pub user_ids: Option<Vec<Uuid>>,
    /// The planned dates the page showed, with new dates of an existing milestone.
    pub expected: Option<ExpectedDates>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanTableBody {
    /// Every milestone that stays and every new one, in the new order.
    pub rows: Vec<PlanTableRow>,
    /// The milestones to remove.
    #[serde(default)]
    pub remove: Vec<Uuid>,
    /// The person agreed that this ends the access named by `409 access_ends`.
    #[serde(default)]
    pub accept_access_ends: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanTableResult {
    /// The plan state after the save (an edit can send a sent or confirmed plan back to draft).
    pub plan_status: PlanStatus,
    /// The milestones in their new order: one id per row, the new ones included.
    pub ids: Vec<Uuid>,
}

/// A refused row: `422` (a rule) or `409` (`milestone_changed`).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanRowError {
    pub error: String,
    /// The index in `rows`; absent when a removal was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<Uuid>,
}

/// A row with its text checked.
struct Row {
    id: MilestoneId,
    new: bool,
    name: Option<String>,
    kind: Option<MilestoneKind>,
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    people: Option<Vec<UserId>>,
    expected: Option<(NaiveDate, NaiveDate)>,
}

impl Row {
    /// The id the caller knows: a new milestone has none yet.
    fn known(&self) -> Option<MilestoneId> {
        (!self.new).then_some(self.id)
    }
}

fn refused(code: &'static str, row: Option<usize>, milestone: Option<MilestoneId>) -> ApiError {
    ApiError::PlanRow {
        code,
        row,
        milestone: milestone.map(|m| m.as_uuid()),
    }
}

fn checked(index: usize, row: PlanTableRow) -> Result<Row, ApiError> {
    let at = |code| refused(code, Some(index), row.id.map(MilestoneId));
    check_dates(&[
        row.planned_start,
        row.planned_end,
        row.expected.map(|e| e.planned_start),
        row.expected.map(|e| e.planned_end),
    ])
    .map_err(|_| at("invalid_date"))?;
    let name = match &row.name {
        Some(n) => Some(clean_name(n).map_err(|_| at("invalid_name"))?),
        None => None,
    };
    if row.id.is_none()
        && (name.is_none()
            || row.kind.is_none()
            || row.planned_start.is_none()
            || row.planned_end.is_none())
    {
        return Err(at("row_incomplete"));
    }
    let people = match &row.user_ids {
        None => None,
        Some(ids) => {
            // The same person twice is one person, as on the single endpoint (FUZZ-9).
            let mut seen = HashSet::new();
            let distinct: Vec<UserId> = ids
                .iter()
                .filter(|u| seen.insert(**u))
                .map(|u| UserId(*u))
                .collect();
            if distinct.len() > MAX_ASSIGNEES {
                return Err(at("too_many_assignees"));
            }
            Some(distinct)
        }
    };
    Ok(Row {
        id: row.id.map_or_else(MilestoneId::new, MilestoneId),
        new: row.id.is_none(),
        name,
        kind: row.kind,
        start: row.planned_start,
        end: row.planned_end,
        people,
        expected: row.expected.map(|e| (e.planned_start, e.planned_end)),
    })
}

#[utoipa::path(
    put, path = "/api/projects/{id}/plan/table", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = PlanTableBody,
    responses((status = 200, body = PlanTableResult), (status = 404),
              (status = 409, body = AccessEnds, description = "access_ends (with the people), plan_changed or milestone_changed"),
              (status = 422, body = PlanRowError))
)]
async fn save(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<PlanTableBody>, JsonRejection>,
) -> Result<Json<PlanTableResult>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.rows.iter().any(|r| r.user_ids.is_some()) {
        require_in(&p, Cap::TaskAssign, project)?;
    }
    if body.rows.len() > MAX_ROWS || body.remove.len() > MAX_ROWS {
        return Err(ApiError::Unprocessable("too_many_items"));
    }
    let rows: Vec<Row> = body
        .rows
        .into_iter()
        .enumerate()
        .map(|(i, r)| checked(i, r))
        .collect::<Result<_, _>>()?;
    let remove: Vec<MilestoneId> = body.remove.into_iter().map(MilestoneId).collect();
    let mut named = HashSet::new();
    if !rows
        .iter()
        .map(|r| r.id)
        .chain(remove.iter().copied())
        .all(|id| named.insert(id))
    {
        return Err(ApiError::Unprocessable("bad_order"));
    }
    let now = state.clock.now();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        // The project lock is taken here, so the table is checked against the plan as it is.
        let access = before_access(c, project).await?;
        let current = db::milestones::list_studio(c, project).await?;
        let existing: HashSet<MilestoneId> = current.iter().map(|m| m.id).collect();
        let kept: HashSet<MilestoneId> = rows
            .iter()
            .filter(|r| !r.new)
            .map(|r| r.id)
            .chain(remove.iter().copied())
            .collect();
        if existing != kept {
            return Err(ApiError::Conflict("plan_changed"));
        }
        let mut save = Save {
            p: &p,
            project,
            rows: &rows,
            now,
            plan: PlanStatus::Draft,
            added: HashSet::new(),
        };
        save.plan = save.status(c).await?;
        save.run(c, &current, &remove).await?;
        ask_first(c, project, &access, body.accept_access_ends).await?;
        Ok::<_, ApiError>(save.plan)
    })
    .await?;
    Ok(Json(PlanTableResult {
        plan_status,
        ids: rows.iter().map(|r| r.id.as_uuid()).collect(),
    }))
}

/// One edit of the table. A refusal that depends on the other rows (two dates that trade places
/// around a pending request, say) is tried again after the others.
#[derive(Clone, Copy)]
enum Edit {
    /// Index in `rows`: an existing milestone's fields, or a new milestone.
    Row(usize),
    Remove(MilestoneId),
}

struct Save<'a> {
    p: &'a Principal,
    project: ProjectId,
    rows: &'a [Row],
    now: DateTime<Utc>,
    plan: PlanStatus,
    /// The rows whose new people were added already.
    added: HashSet<usize>,
}

impl Save<'_> {
    async fn status(&self, c: &mut PgConnection) -> Result<PlanStatus, ApiError> {
        let plan = db::projects::get_studio(c, self.project)
            .await?
            .ok_or(ApiError::NotFound)?
            .plan_status;
        Ok(PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft))
    }

    async fn run(
        &mut self,
        c: &mut PgConnection,
        current: &[MilestoneRow],
        remove: &[MilestoneId],
    ) -> Result<(), ApiError> {
        let edits = (0..self.rows.len()).map(Edit::Row).collect();
        let left = self.apply(c, current, edits).await?;
        // People are added before any are taken away or their milestone goes, so someone who moves
        // from one milestone to another keeps their access and their comments.
        let before = db::milestones::list_assignees(c, self.project).await?;
        self.people(c, &before, true).await?;
        let mut left: Vec<Edit> = left.into_iter().map(|(e, _)| e).collect();
        left.extend(remove.iter().map(|id| Edit::Remove(*id)));
        let left = self.apply(c, current, left).await?;
        self.reorder(c, left.is_empty()).await?;
        let last: Vec<Edit> = left.iter().map(|(e, _)| *e).collect();
        if let Some((edit, code)) = self.apply(c, current, last).await?.into_iter().next() {
            return Err(match edit {
                Edit::Row(i) => refused(code, Some(i), self.rows[i].known()),
                Edit::Remove(id) => refused(code, None, Some(id)),
            });
        }
        // A row saved only now may have changed what the order allows.
        self.reorder(c, true).await?;
        self.people(c, &before, true).await?;
        self.people(c, &before, false).await
    }

    /// Apply `edits`, going round until nothing more goes through; answers the refused ones.
    async fn apply(
        &mut self,
        c: &mut PgConnection,
        current: &[MilestoneRow],
        mut edits: Vec<Edit>,
    ) -> Result<Vec<(Edit, &'static str)>, ApiError> {
        loop {
            let mut left = Vec::new();
            for edit in &edits {
                let out = match *edit {
                    Edit::Row(i) => self.row(c, current, i).await?,
                    Edit::Remove(id) => self.remove(c, id).await?,
                };
                match out {
                    EditOutcome::Applied { plan_status } => self.plan = plan_status,
                    EditOutcome::Refused(code) => left.push((*edit, code)),
                    EditOutcome::NotFound => return Err(ApiError::NotFound),
                }
            }
            if left.is_empty() || left.len() == edits.len() {
                return Ok(left);
            }
            edits = left.into_iter().map(|(e, _)| e).collect();
        }
    }

    async fn row(
        &self,
        c: &mut PgConnection,
        current: &[MilestoneRow],
        index: usize,
    ) -> Result<EditOutcome, ApiError> {
        let row = &self.rows[index];
        let Some(seen) = current.iter().find(|m| m.id == row.id) else {
            return self.create(c, row).await;
        };
        // The table sends what the person sees: only what differs is an edit. A template's
        // placeholder dates become real when the row carries dates, as on the single edit.
        let same = row.name.as_ref().is_none_or(|n| *n == seen.name)
            && row.kind.is_none_or(|k| k == seen.kind)
            && row.start.is_none_or(|d| d == seen.planned_start)
            && row.end.is_none_or(|d| d == seen.planned_end)
            && !(seen.dates_placeholder && (row.start.is_some() || row.end.is_some()));
        if same {
            return Ok(EditOutcome::Applied {
                plan_status: self.plan,
            });
        }
        let patch = MilestonePatch {
            name: row.name.as_deref(),
            kind: row.kind,
            planned_start: row.start,
            planned_end: row.end,
            agreed_date: None,
        };
        let (out, change) =
            db::milestones::update_expecting(c, row.id, &patch, row.expected, self.now).await?;
        if out == EditOutcome::Refused("milestone_changed") {
            return Err(refused("milestone_changed", Some(index), Some(row.id)));
        }
        if let Some(ch) = change {
            let data = json!({ "before": values(&ch.before), "after": values(&ch.after) });
            self.record(c, "milestone.updated", Some(row.id), data)
                .await?;
        }
        Ok(out)
    }

    async fn create(&self, c: &mut PgConnection, row: &Row) -> Result<EditOutcome, ApiError> {
        // `checked` made sure of all four.
        let (Some(name), Some(kind), Some(planned_start), Some(planned_end)) =
            (&row.name, row.kind, row.start, row.end)
        else {
            return Ok(EditOutcome::Refused("row_incomplete"));
        };
        let input = MilestoneInput {
            name,
            kind,
            planned_start,
            planned_end,
        };
        let out = db::milestones::create(c, self.project, row.id, &input, self.now).await?;
        if matches!(out, EditOutcome::Applied { .. }) {
            let data = json!({
                "kind": kind,
                "after": {
                    "name": name,
                    "kind": kind,
                    "planned_start": planned_start,
                    "planned_end": planned_end,
                    "agreed_date": null,
                }
            });
            self.record(c, "milestone.created", Some(row.id), data)
                .await?;
        }
        Ok(out)
    }

    async fn remove(&self, c: &mut PgConnection, id: MilestoneId) -> Result<EditOutcome, ApiError> {
        let (out, gone) = db::milestones::delete_returning(c, id, self.now).await?;
        if let Some(m) = gone {
            let data = json!({ "before": values(&m) });
            self.record(c, "milestone.deleted", Some(id), data).await?;
        }
        Ok(out)
    }

    /// Put the milestones that exist in the table's order. Removals still waiting keep their place
    /// at the end; with `strict`, a refused order is an error, otherwise it is tried again later.
    async fn reorder(&mut self, c: &mut PgConnection, strict: bool) -> Result<(), ApiError> {
        let live = db::milestones::list_studio(c, self.project).await?;
        let is_live = |id: MilestoneId| live.iter().any(|m| m.id == id);
        let mut wanted: Vec<MilestoneId> = self
            .rows
            .iter()
            .map(|r| r.id)
            .filter(|id| is_live(*id))
            .collect();
        wanted.extend(
            live.iter()
                .map(|m| m.id)
                .filter(|id| !self.rows.iter().any(|r| r.id == *id)),
        );
        if live.iter().map(|m| m.id).eq(wanted.iter().copied()) {
            return Ok(());
        }
        match db::milestones::reorder(c, self.project, &wanted, self.now).await? {
            EditOutcome::Applied { plan_status } => self.plan = plan_status,
            EditOutcome::Refused(code) if strict => return Err(ApiError::Unprocessable(code)),
            EditOutcome::Refused(_) => return Ok(()),
            EditOutcome::NotFound => return Err(ApiError::NotFound),
        }
        self.record(
            c,
            "milestone.reordered",
            None,
            json!({ "count": wanted.len() }),
        )
        .await
    }

    /// The people of each row that names them: first everyone is added (`adding`), at the end the
    /// list becomes exactly what the row says. Each person added or taken off has one audit entry,
    /// in the shape of the single endpoint, so the notifier tells each of them.
    async fn people(
        &mut self,
        c: &mut PgConnection,
        before: &[(MilestoneId, UserId, String)],
        adding: bool,
    ) -> Result<(), ApiError> {
        let today = today_ist(self.now);
        for (index, row) in self.rows.iter().enumerate() {
            let Some(people) = &row.people else {
                continue;
            };
            if adding && self.added.contains(&index) {
                continue;
            }
            let had: Vec<UserId> = before
                .iter()
                .filter(|(m, _, _)| *m == row.id)
                .map(|(_, u, _)| *u)
                .collect();
            let added: Vec<UserId> = people
                .iter()
                .copied()
                .filter(|u| !had.contains(u))
                .collect();
            let gone: Vec<UserId> = had
                .iter()
                .copied()
                .filter(|u| !people.contains(u))
                .collect();
            let (key, who, list) = if adding {
                let union: Vec<UserId> = had.iter().chain(&added).copied().collect();
                ("to", added, union)
            } else {
                ("from", gone, people.clone())
            };
            if who.is_empty() {
                continue;
            }
            // Whether access ends is judged once, for the whole table (`ask_first`).
            match db::milestones::set_assignees_consented(
                c,
                row.id,
                &list,
                true,
                today,
                self.p.user_id,
                self.now,
            )
            .await?
            {
                AssignOutcome::Applied | AssignOutcome::AccessEnds(_) => {}
                // A new milestone that was refused for now gets its people on the next pass.
                AssignOutcome::NotFound if adding && row.new => continue,
                AssignOutcome::NotFound => return Err(ApiError::NotFound),
                AssignOutcome::Refused(code) => {
                    return Err(refused(code, Some(index), row.known()));
                }
            }
            if adding {
                self.added.insert(index);
            }
            for user in who {
                let mut data = json!({
                    "project": self.project, "source": "planning", "count": people.len(),
                });
                data[key] = json!(user);
                self.record(c, "milestone.assigned", Some(row.id), data)
                    .await?;
            }
        }
        Ok(())
    }

    async fn record(
        &self,
        c: &mut PgConnection,
        action: &'static str,
        milestone: Option<MilestoneId>,
        data: serde_json::Value,
    ) -> Result<(), ApiError> {
        let id = milestone.map(|m| m.as_uuid());
        record(c, audit(self.p, action, id, self.project, data, self.now)).await?;
        Ok(())
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(save),
    components(schemas(PlanTableRow, PlanTableBody, PlanTableResult, PlanRowError))
)]
pub struct Doc;
