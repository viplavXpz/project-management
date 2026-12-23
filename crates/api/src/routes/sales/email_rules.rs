//! The client's email (owner's decisions, 23 Dec 2026, plan "sales rules" D): the reminder card's
//! list, adding an email from it, and "Client won't share an email". Paths:
//! `/api/sales/me/needs-email`, `/api/sales/people/{id}/email`,
//! `/api/sales/people/{id}/email-wont-share`.
//!
//! The rule that Mail brochure and Meeting scheduled need an email is checked where statuses are
//! set (`db::sales::email::require_email`); its refusal is `email_required` with
//! [`domain::sales::email::EMAIL_REQUIRED`].

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use db::sales::email as dbe;
use db::tx::with_user;
use domain::sales::crm::record::clean_email;
use domain::sales::email::{INVALID_EMAIL, REMINDER_LIMIT};
use domain::sales::ids::SalesPersonId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, coded_msg, json_body, not_found, unprocessable_msg};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/me/needs-email", get(needs_email))
        .route("/api/sales/people/{id}/email", post(add_email))
        .route("/api/sales/people/{id}/email-wont-share", post(wont_share))
}

/// One lead of the reminder.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NeedsEmailItem {
    pub id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The status key.
    pub status: String,
    /// Its name ("Call back").
    pub status_label: String,
}

/// The rep's own open leads at Call back, Mail brochure, Meeting scheduled, Discovery call done
/// or Future prospect whose email is missing (none, or bounced), not marked "won't share".
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NeedsEmail {
    /// How many there are in all.
    pub total: i64,
    /// The first 20: meetings first, then Mail brochure, Call back, Discovery call done, Future
    /// prospect; by the next action day within each.
    pub people: Vec<NeedsEmailItem>,
}

#[utoipa::path(
    get, path = "/api/sales/me/needs-email", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = NeedsEmail), (status = 404, description = "no sales access"))
)]
async fn needs_email(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<Json<NeedsEmail>, Fail> {
    let (total, rows, names) = with_user(&state.db, p.user_id, async |c| {
        let (total, rows) = dbe::needs_email_list(c, p.user_id, REMINDER_LIMIT).await?;
        let names = db::sales::people::status_names(c).await?;
        Ok::<_, sqlx::Error>((total, rows, names))
    })
    .await?;
    Ok(Json(NeedsEmail {
        total,
        people: rows
            .into_iter()
            .map(|r| NeedsEmailItem {
                id: r.id,
                name: r.name,
                company_name: r.company_name,
                status_label: names.label(&r.status),
                status: r.status,
            })
            .collect(),
    }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddEmail {
    /// The client's email address. Missing reads as empty, so a lead the caller cannot see
    /// answers 404 before the address is judged (the permission matrix).
    #[serde(default)]
    pub email: String,
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/email", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = AddEmail,
    responses(
        (status = 204, description = "saved: as an email edit, and the lead leaves the reminder"),
        (status = 404),
        (status = 422, description = "invalid_email (with `message`)")
    )
)]
async fn add_email(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<AddEmail>, JsonRejection>,
) -> Result<StatusCode, Fail> {
    let now = state.clock.now();
    let b = json_body(body)?;
    let email = clean_email(&b.email).ok().flatten();
    // Whether the caller sees the lead comes first: another rep's lead is 404 whatever was sent.
    let saved = with_user(&state.db, p.user_id, async |c| {
        let seen: Option<i32> = sqlx::query_scalar("select 1 from app.sales_people where id = $1")
            .bind(id)
            .fetch_optional(&mut *c)
            .await?;
        match (seen, &email) {
            (None, _) => Ok(None),
            (Some(_), None) => Ok(Some(false)),
            (Some(_), Some(e)) => dbe::save_email(c, SalesPersonId(id), e, now)
                .await
                .map(Some),
        }
    })
    .await?;
    match saved {
        None => Err(not_found()),
        Some(false) if email.is_none() => Err(unprocessable_msg("invalid_email", INVALID_EMAIL)),
        Some(true) => Ok(StatusCode::NO_CONTENT),
        Some(false) => Err(not_found()),
    }
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/email-wont-share", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "recorded on the lead's history; the reminder stops for it until an email is added"),
        (status = 404),
        (status = 409, description = "not_needed (with `message`): the lead has an email, or is not at a status the reminder covers; nothing is written")
    )
)]
async fn wont_share(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Fail> {
    let now = state.clock.now();
    let done = with_user(&state.db, p.user_id, async |c| {
        dbe::wont_share(c, p.user_id, SalesPersonId(id), now).await
    })
    .await?;
    match done {
        dbe::WontShare::Done => Ok(StatusCode::NO_CONTENT),
        dbe::WontShare::NotFound => Err(not_found()),
        dbe::WontShare::NotNeeded => Err(coded_msg(StatusCode::CONFLICT, "not_needed", NOT_NEEDED)),
    }
}

/// The sentence of `409 not_needed`.
const NOT_NEEDED: &str = "This lead no longer needs an email. Reload to see it as it is now.";

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(needs_email, add_email, wont_share),
    components(schemas(NeedsEmail, NeedsEmailItem, AddEmail))
)]
pub struct Doc;
