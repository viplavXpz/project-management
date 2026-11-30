//! The client-safe project history, and the on-behalf shapes every record route shares
//! (Plan 3B D3, D10).
//!
//! - `GET /api/projects/{id}/history` (`project.view`): newest day first, at most 200 entries.
//!   Clients get [`HistoryEntryClient`]: who acted is `{side: "client", name}` or
//!   `{side: "studio"}`, and a decision the studio recorded on their behalf carries how, when
//!   and the note, never who recorded it. Studio users get [`HistoryEntryStudio`]: the actor
//!   and the recorder as `PersonRef`, studio names only with `people.view_artist_names`
//!   (otherwise "Studio").
//! - `facts` are explicit per-kind structs ([`HistoryFactsClient`]), never the stored JSON
//!   passed through, so a key that is not client-safe can never reach a client by accident.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, NaiveDate, Utc};
use db::history::HistoryRow;
use db::on_behalf::OnBehalfRow;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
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
    routes::milestones::PersonRef,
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
    /// The day (IST) the client agreed: not after today, not before the project was created.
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

/// The same record as studio users read it, with the recorder.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OnBehalfStudio {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
    /// Named with `people.view_artist_names`, otherwise "Studio".
    pub recorded_by: PersonRef,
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

    /// A studio person as a `PersonRef`: the name, or "Studio".
    pub fn person(&self, user: UserId) -> PersonRef {
        PersonRef {
            user_id: user.as_uuid(),
            name: self
                .names
                .get(&user.as_uuid())
                .cloned()
                .unwrap_or_else(|| STUDIO.to_string()),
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
        }
    }
}

/// Who acted, as the client reads it: a client person by name, or "the studio".
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(tag = "side", rename_all = "snake_case")]
pub enum HistoryActorClient {
    Client { name: String },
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

/// The facts of one entry, by kind. Client-safe values only; the same for both audiences.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub enum HistoryFactsClient {
    PlanConfirmed(PlanConfirmedFacts),
    DateChange(DateChangeFacts),
    Finals(FinalsFacts),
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
    /// "Studio". Absent only when the stored row names nobody.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<PersonRef>,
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

fn client_entry(row: HistoryRow) -> Result<HistoryEntryClient, ApiError> {
    let facts = facts_of(&row)?;
    let by = match row.actor_side {
        Side::Client => HistoryActorClient::Client {
            name: client_name(&row),
        },
        Side::Studio => HistoryActorClient::Studio,
    };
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
        facts,
    })
}

fn studio_entry(row: HistoryRow, names: &StudioNames) -> Result<HistoryEntryStudio, ApiError> {
    let facts = facts_of(&row)?;
    let by = row.actor.map(|user| match row.actor_side {
        Side::Client => PersonRef {
            user_id: user.as_uuid(),
            name: client_name(&row),
        },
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

#[utoipa::path(
    get, path = "/api/projects/{id}/history", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = HistoryDoc), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let studio = p.side == Side::Studio;
    let (rows, names) = load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
        // The project itself must be visible: an empty history of an unknown id is a 404.
        if db::on_behalf::project_created_ist(c, project)
            .await?
            .is_none()
        {
            return Ok(None);
        }
        let rows = db::history::list(c, project, HISTORY_LIMIT).await?;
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
        Ok(Some((rows, names)))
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
                .map(client_entry)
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
        OnBehalfClient,
        OnBehalfStudio,
        HistoryKind,
        HistoryActorClient,
        PlanConfirmedFacts,
        DateChangeFacts,
        FinalsFacts,
        HistoryFactsClient,
        HistoryEntryClient,
        HistoryEntryStudio,
        HistoryDoc
    ))
)]
pub struct Doc;
