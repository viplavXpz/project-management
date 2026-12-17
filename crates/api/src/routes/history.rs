//! The client-safe project history, and the on-behalf shapes every record route shares
//! (Plan 3B D3, D10).
//!
//! - `GET /api/projects/{id}/history?before=<entry id>` (`project.view`): newest day first, at
//!   most 200 entries a page; `before` (an entry's id) gives the page after that entry (gate
//!   C-8: a short page is the last one). An unknown entry is `404`, a malformed one `400`.
//!   Clients get [`HistoryEntryClient`]: who acted is `{side: "client", name}` or
//!   `{side: "studio"}`, and a decision the studio recorded on their behalf carries how, when
//!   and the note, never who recorded it. Studio users get [`HistoryEntryStudio`]: the actor
//!   and the recorder as [`ActorRef`], studio names only with `people.view_artist_names`
//!   (otherwise "Studio", and then no id: gate S-5). Both carry `at`, when the entry was
//!   written, next to `happened_on` (gate P-4: a backdated record shows both days).
//! - `facts` are explicit per-kind structs ([`HistoryFactsClient`]), never the stored JSON
//!   passed through, so a key that is not client-safe can never reach a client by accident.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, NaiveDate, Utc};
use db::history::HistoryRow;
use db::on_behalf::OnBehalfRow;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{HistoryEntryId, ProjectId, UserId, VersionId};
use domain::on_behalf::{Agreement, AgreementInput, Channel, validate_agreement};
use domain::planning::{ChangeKind, today_ist};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, load_in_project, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/history", get(list))
}

/// The most entries one read returns.
const HISTORY_LIMIT: i64 = 200;

/// The name studio people get without `people.view_artist_names`.
pub const STUDIO: &str = "Studio";

// ---------------------------------------------------------------------------------------------
// The agreement and the record, shared by the record routes and the read views
// ---------------------------------------------------------------------------------------------

/// How and when the client agreed outside the portal. The note is shown to the client verbatim.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct AgreementBody {
    /// `call | meeting | email | whatsapp | other`.
    pub via: String,
    /// The day (IST) the client agreed: not after today, not more than a year before the
    /// project was created (`agreed_too_long_ago`).
    pub agreed_on: NaiveDate,
    /// 1-300 characters; the client reads it as written.
    pub note: String,
}

/// Validate an agreement for `project` against today in IST (the injected clock) and the day the
/// project was created. `404` when the caller cannot see the project; `422` with the agreement
/// codes otherwise. Call it inside the write's transaction, after the capability check.
pub async fn agreement(
    c: &mut PgConnection,
    project: ProjectId,
    body: &AgreementBody,
    now: DateTime<Utc>,
) -> Result<Agreement, ApiError> {
    let created = db::on_behalf::project_created_ist(c, project)
        .await?
        .ok_or(ApiError::NotFound)?;
    validate_agreement(
        &AgreementInput {
            via: body.via.clone(),
            agreed_on: body.agreed_on,
            note: body.note.clone(),
        },
        today_ist(now),
        created,
    )
    .map_err(ApiError::Unprocessable)
}

/// A decision the studio recorded on the client's behalf, as the client reads it: how, when
/// and the note; never who recorded it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OnBehalfClient {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
}

/// How an approval was given, as the client reads it (critique M1): by a person of theirs in the
/// portal, or agreed elsewhere and added by the studio. The studio person is named only when they
/// are the project's contact, whom the client knows by name already.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum ApprovalHow {
    Portal {
        name: String,
        by_you: bool,
    },
    Recorded {
        via: Channel,
        agreed_on: NaiveDate,
        note: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        added_by: Option<String>,
    },
}

/// The project's contact (id and name), to decide what a client may read ([`ApprovalHow`]).
pub(crate) type ContactPerson = (UserId, String);

/// How the approval that completed `version` was given, if there is one. `me` is the reader (in a
/// preview the previewed person). Client context.
pub(crate) async fn approval_how(
    c: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    me: UserId,
) -> Result<Option<ApprovalHow>, sqlx::Error> {
    let Some(a) = db::approvals::latest(c, version).await? else {
        return Ok(None);
    };
    if let Some(r) = a.on_behalf {
        let contact = db::contact::recording_contacts(c, &[project])
            .await?
            .remove(&project.as_uuid());
        return Ok(Some(ApprovalHow::Recorded {
            via: r.via,
            agreed_on: r.agreed_on,
            note: r.note,
            added_by: added_by(contact.as_ref(), r.recorded_by),
        }));
    }
    let name = db::users::display_name(c, a.approved_by).await?;
    Ok(Some(ApprovalHow::Portal {
        name: name.unwrap_or_else(|| db::comments::FORMER_MEMBER.to_string()),
        by_you: a.approved_by == me,
    }))
}

fn added_by(contact: Option<&ContactPerson>, recorder: UserId) -> Option<String> {
    contact
        .filter(|(id, _)| *id == recorder)
        .map(|(_, name)| name.clone())
}

/// Someone who acted on a client decision, as studio users read them: a client person by id and
/// name; a studio person by id and name with `people.view_artist_names`, otherwise only as
/// "Studio" with no id (gate S-5: an id would tell studio people apart all the same).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ActorRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Uuid>,
    pub name: String,
}

impl ActorRef {
    /// A person named by their display name (a client person, or a studio person whose name
    /// the caller may see).
    pub fn named(user: UserId, name: String) -> Self {
        ActorRef {
            user_id: Some(user.as_uuid()),
            name,
        }
    }
}

/// The same record as studio users read it, with the recorder.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OnBehalfStudio {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
    /// Named with `people.view_artist_names`, otherwise "Studio" (and no id).
    pub recorded_by: ActorRef,
    pub recorded_at: String,
}

/// Display names of studio people for `caller`: the names with `people.view_artist_names`,
/// otherwise nothing (every studio person is then "Studio").
pub struct StudioNames {
    names: HashMap<Uuid, String>,
}

impl StudioNames {
    /// Load the names of `ids` when the caller may see them.
    pub async fn load(
        c: &mut PgConnection,
        caller: &Principal,
        project: ProjectId,
        ids: impl IntoIterator<Item = UserId>,
    ) -> Result<Self, sqlx::Error> {
        if !can(caller, Cap::PeopleViewArtistNames, Some(project)) {
            return Ok(StudioNames {
                names: HashMap::new(),
            });
        }
        let mut ids: Vec<Uuid> = ids.into_iter().map(|u| u.as_uuid()).collect();
        ids.sort_unstable();
        ids.dedup();
        Ok(StudioNames {
            names: db::tasks::display_names(c, &ids).await?,
        })
    }

    /// A studio person: their id and name, or "Studio" and no id.
    pub fn person(&self, user: UserId) -> ActorRef {
        match self.names.get(&user.as_uuid()) {
            Some(name) => ActorRef::named(user, name.clone()),
            None => ActorRef {
                user_id: None,
                name: STUDIO.to_string(),
            },
        }
    }

    /// The studio view of a record with its recorder.
    pub fn on_behalf(
        &self,
        via: Channel,
        agreed_on: NaiveDate,
        note: String,
        recorded_by: UserId,
        recorded_at: DateTime<Utc>,
    ) -> OnBehalfStudio {
        OnBehalfStudio {
            via,
            agreed_on,
            note,
            recorded_by: self.person(recorded_by),
            recorded_at: instant(recorded_at),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// History
// ---------------------------------------------------------------------------------------------

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKind {
    PlanConfirmed,
    DateChangeApproved,
    DateChangeDeclined,
    FinalsReleased,
    FinalsWithdrawn,
    FeedbackSent,
    ItemsApproved,
    VersionApproved,
    ExtraRoundRequested,
    ExtraRoundDecided,
    ReviewReopened,
    /// Changes checked ("looks good") without comments or approvals (fix round A).
    ChangesChecked,
    /// The studio moved the open dates after a late answer (0128).
    DatesShifted,
    /// The project went on hold (0128).
    ProjectPaused,
    /// It was picked up again (0128).
    ProjectResumed,
}

impl From<db::history::HistoryKind> for HistoryKind {
    fn from(k: db::history::HistoryKind) -> Self {
        use db::history::HistoryKind as K;
        match k {
            K::PlanConfirmed => HistoryKind::PlanConfirmed,
            K::DateChangeApproved => HistoryKind::DateChangeApproved,
            K::DateChangeDeclined => HistoryKind::DateChangeDeclined,
            K::FinalsReleased => HistoryKind::FinalsReleased,
            K::FinalsWithdrawn => HistoryKind::FinalsWithdrawn,
            K::FeedbackSent => HistoryKind::FeedbackSent,
            K::ItemsApproved => HistoryKind::ItemsApproved,
            K::VersionApproved => HistoryKind::VersionApproved,
            K::ExtraRoundRequested => HistoryKind::ExtraRoundRequested,
            K::ExtraRoundDecided => HistoryKind::ExtraRoundDecided,
            K::ReviewReopened => HistoryKind::ReviewReopened,
            K::ChangesChecked => HistoryKind::ChangesChecked,
            K::DatesShifted => HistoryKind::DatesShifted,
            K::ProjectPaused => HistoryKind::ProjectPaused,
            K::ProjectResumed => HistoryKind::ProjectResumed,
        }
    }
}

/// Who acted, as the client reads it: a client person by name, or "the studio".
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(tag = "side", rename_all = "snake_case")]
pub enum HistoryActorClient {
    Client {
        name: String,
        /// The reader did it: the page says "you" (UX review 11.5).
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        by_you: bool,
    },
    Studio,
}

/// A plan version confirmed.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct PlanConfirmedFacts {
    pub version: i32,
}

/// A date change decided, as the client was told it.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DateChangeFacts {
    pub change_kind: ChangeKind,
    pub milestone_name: String,
    pub from: NaiveDate,
    /// Moves only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
    /// The studio's reason for the change, as the client read it on the request (gate P-5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A final released to the client, or withdrawn (with the reason the client reads).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct FinalsFacts {
    pub client_number: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Withdrawals only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A review event (Plan 4 D41), as both audiences read it. Slices B and D write these keys in
/// `project_history.facts`; every field but the milestone is optional by kind:
/// `feedback_sent` (round, comments, items_approved, extra), `items_approved` (round,
/// items_approved), `version_approved` (items_approved), `extra_round_requested` (round),
/// `extra_round_decided` (round, decision, reason when declined), `review_reopened` (reason),
/// `changes_checked` (checked).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ReviewEventFacts {
    pub milestone_name: String,
    /// "Version N" as the client numbers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_client_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_approved: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<bool>,
    /// `feedback_sent`: the comments were added to a round sent before (owner answer 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<bool>,
    /// `changes_checked`: how many changes the answer checked "looks good".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<i32>,
    /// `approved | declined` (extra-round decisions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<String>,
    /// The decline reason or the reopen reason, as the client reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// One step whose date moved, as the client reads it (0128).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DelayMoveFacts {
    pub milestone_name: String,
    /// `review` or `delivery`.
    pub kind: String,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

/// `dates_shifted`, `project_paused`, `project_resumed` (0128).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DelayFacts {
    /// `client_late` (dates moved after a late answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// Working days the dates moved by, or the project was paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<i32>,
    /// The step whose answer was late.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrived_on: Option<NaiveDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_on: Option<NaiveDate>,
    /// Why the project is on hold, in the studio's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Resumed: whether the dates moved by the paused days.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<DelayMoveFacts>,
}

/// The facts of one entry, by kind. Client-safe values only; the same for both audiences.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub enum HistoryFactsClient {
    PlanConfirmed(PlanConfirmedFacts),
    DateChange(DateChangeFacts),
    Finals(FinalsFacts),
    Review(ReviewEventFacts),
    Delay(DelayFacts),
}

impl HistoryFactsClient {
    /// Pick the kind's fields out of the stored facts; any other key is dropped.
    fn from_stored(kind: db::history::HistoryKind, facts: &serde_json::Value) -> Option<Self> {
        use db::history::HistoryKind as K;
        let facts = facts.clone();
        match kind {
            K::PlanConfirmed => serde_json::from_value(facts)
                .ok()
                .map(HistoryFactsClient::PlanConfirmed),
            K::DateChangeApproved | K::DateChangeDeclined => serde_json::from_value(facts)
                .ok()
                .map(HistoryFactsClient::DateChange),
            K::FinalsReleased | K::FinalsWithdrawn => serde_json::from_value(facts)
                .ok()
                .map(HistoryFactsClient::Finals),
            K::FeedbackSent
            | K::ItemsApproved
            | K::VersionApproved
            | K::ExtraRoundRequested
            | K::ExtraRoundDecided
            | K::ReviewReopened
            | K::ChangesChecked => serde_json::from_value(facts)
                .ok()
                .map(HistoryFactsClient::Review),
            K::DatesShifted | K::ProjectPaused | K::ProjectResumed => serde_json::from_value(facts)
                .ok()
                .map(HistoryFactsClient::Delay),
        }
    }
}

/// One history entry as client users read it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HistoryEntryClient {
    pub id: Uuid,
    pub kind: HistoryKind,
    pub at: String,
    /// The IST day it happened: the day agreed, for a decision recorded on the client's behalf.
    pub happened_on: NaiveDate,
    pub by: HistoryActorClient,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfClient>,
    /// Approvals only (`version_approved`, `items_approved`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_how: Option<ApprovalHow>,
    pub facts: HistoryFactsClient,
}

/// One history entry as studio users read it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HistoryEntryStudio {
    pub id: Uuid,
    pub kind: HistoryKind,
    pub at: String,
    pub happened_on: NaiveDate,
    /// `client` or `studio`: whose action it was (a recorded decision is the studio's).
    pub actor_side: String,
    /// Client people by name; studio people need `people.view_artist_names`, otherwise
    /// "Studio" with no id. Absent only when the stored row names nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<ActorRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfStudio>,
    pub facts: HistoryFactsClient,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum HistoryDoc {
    Studio(Vec<HistoryEntryStudio>),
    Client(Vec<HistoryEntryClient>),
}

fn facts_of(row: &HistoryRow) -> Result<HistoryFactsClient, ApiError> {
    HistoryFactsClient::from_stored(row.kind, &row.facts)
        .ok_or(ApiError::Internal("history facts do not match their kind"))
}

/// A client actor's name as it was at the time.
fn client_name(row: &HistoryRow) -> String {
    row.facts
        .get("actor_name")
        .and_then(|n| n.as_str())
        .unwrap_or("Client")
        .to_string()
}

pub(crate) fn client_entry(
    row: HistoryRow,
    contact: Option<&ContactPerson>,
    me: UserId,
) -> Result<HistoryEntryClient, ApiError> {
    let facts = facts_of(&row)?;
    let by = match row.actor_side {
        Side::Client => HistoryActorClient::Client {
            name: client_name(&row),
            by_you: row.actor == Some(me),
        },
        Side::Studio => HistoryActorClient::Studio,
    };
    let approval = matches!(
        row.kind,
        db::history::HistoryKind::VersionApproved | db::history::HistoryKind::ItemsApproved
    );
    let approved_how = approval.then(|| match &row.on_behalf {
        Some(r) => ApprovalHow::Recorded {
            via: r.via,
            agreed_on: r.agreed_on,
            note: r.note.clone(),
            added_by: added_by(contact, r.recorded_by),
        },
        None => ApprovalHow::Portal {
            name: client_name(&row),
            by_you: row.actor == Some(me),
        },
    });
    Ok(HistoryEntryClient {
        id: row.id.as_uuid(),
        kind: row.kind.into(),
        at: instant(row.at),
        happened_on: row.happened_on,
        by,
        on_behalf: row.on_behalf.map(|r: OnBehalfRow| OnBehalfClient {
            via: r.via,
            agreed_on: r.agreed_on,
            note: r.note,
        }),
        approved_how,
        facts,
    })
}

fn studio_entry(row: HistoryRow, names: &StudioNames) -> Result<HistoryEntryStudio, ApiError> {
    let facts = facts_of(&row)?;
    let by = row.actor.map(|user| match row.actor_side {
        Side::Client => ActorRef::named(user, client_name(&row)),
        Side::Studio => names.person(user),
    });
    Ok(HistoryEntryStudio {
        id: row.id.as_uuid(),
        kind: row.kind.into(),
        at: instant(row.at),
        happened_on: row.happened_on,
        actor_side: match row.actor_side {
            Side::Client => "client",
            Side::Studio => "studio",
        }
        .to_string(),
        by,
        on_behalf: row
            .on_behalf
            .map(|r| names.on_behalf(r.via, r.agreed_on, r.note, r.recorded_by, r.recorded_at)),
        facts,
    })
}

/// The page of history to read.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct HistoryQuery {
    /// An entry's id: the page continues after it (older entries).
    pub before: Option<String>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/history", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), HistoryQuery),
    responses((status = 200, body = HistoryDoc), (status = 400), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let before = match query.before.as_deref() {
        None => None,
        Some(text) => Some(HistoryEntryId(
            text.parse::<Uuid>().map_err(|_| ApiError::InvalidRequest)?,
        )),
    };
    let studio = p.side == Side::Studio;
    let (rows, names, contact) =
        load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
            // The project itself must be visible: an empty history of an unknown id is a 404.
            if db::on_behalf::project_created_ist(c, project)
                .await?
                .is_none()
            {
                return Ok(None);
            }
            let Some(rows) = db::history::page(c, project, HISTORY_LIMIT, before).await? else {
                return Ok(None);
            };
            let names = if studio {
                let mut ids: Vec<UserId> = Vec::new();
                for r in &rows {
                    if r.actor_side == Side::Studio {
                        ids.extend(r.actor);
                    }
                    ids.extend(r.on_behalf.as_ref().map(|o| o.recorded_by));
                }
                Some(StudioNames::load(c, &p, project, ids).await?)
            } else {
                None
            };
            let contact = db::contact::recording_contacts(c, &[project])
                .await?
                .remove(&project.as_uuid());
            Ok(Some((rows, names, contact)))
        })
        .await?;
    match names {
        Some(names) => {
            let out = rows
                .into_iter()
                .map(|r| studio_entry(r, &names))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Json(out).into_response())
        }
        None => {
            let out = rows
                .into_iter()
                .map(|r| client_entry(r, contact.as_ref(), p.user_id))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Json(out).into_response())
        }
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list),
    components(schemas(
        AgreementBody,
        ActorRef,
        OnBehalfClient,
        ApprovalHow,
        OnBehalfStudio,
        HistoryKind,
        HistoryActorClient,
        PlanConfirmedFacts,
        DateChangeFacts,
        FinalsFacts,
        ReviewEventFacts,
        DelayFacts,
        DelayMoveFacts,
        HistoryFactsClient,
        HistoryEntryClient,
        HistoryEntryStudio,
        HistoryDoc
    ))
)]
pub struct Doc;
