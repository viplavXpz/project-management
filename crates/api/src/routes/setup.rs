//! `GET /api/setup`: the setup checklist (UI redesign, Part 3).
//!
//! Each person gets only the items the spec's table gives them (`domain::setup`): `google` for
//! sales people (`sales.use`), `calling_reps` for `sales.calling_admin`, `apollo` for
//! `sales.import`, `invite_team` for `users.manage`, and the server's own items
//! (`calling_server`, `whatsapp_real`, `email_notices`, `ai_helper`) for the Admin, by
//! `settings.manage` (the right of Settings > Health's system part). A person with none gets
//! `{ items: [] }`; a client gets `404`.
//!
//! Facts are read in one read-only transaction of the caller's own, and only for the items shown:
//! - `google`: the person's own row of `app.sales_google_connections` (state `connected`).
//! - `calling_reps`: the Calling page's own reads, `app.sales_reps` (active reps) and the studio's
//!   softphones; a rep is set up when their softphone is set up at the provider
//!   (a provider user is present), whatever its on/off switch says (ruling R27).
//! - `invite_team`: Settings > People's own list, active studio people.
//! - The server's items: the names of the missing required calling settings, `WHATSAPP_PROVIDER`,
//!   `NOTIFY_EMAIL` with `EMAIL_PROVIDER`, whether the Apollo and Gemini keys are present. Never
//!   a setting's value.

use axum::{Json, Router, extract::State, routing::get};
use db::sales::access;
use db::sales::calling::softphones;
use db::sales::google::connections;
use db::tx::with_user_read_only;
use db::users::{self, AccountStatus};
use domain::principal::Side;
use domain::setup::{Facts, Google, ItemId, Rights, SetupItem, build};
use serde::Serialize;

use crate::config::{EmailProvider, WhatsAppProvider};
use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/setup", get(checklist))
}

/// The person's checklist, in the table's order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SetupView {
    pub items: Vec<SetupItem>,
}

#[utoipa::path(
    get, path = "/api/setup", tag = "session",
    security(("session" = [])),
    responses(
        (status = 200, body = SetupView),
        (status = 401, description = "signed_out"),
        (status = 404, description = "a client")
    )
)]
async fn checklist(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<SetupView>, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let ids = Rights::of(&p).items();
    let shown = |id: ItemId| ids.contains(&id);
    let config = &state.config;
    let mut facts = Facts {
        calling_missing: if shown(ItemId::CallingServer) {
            state
                .sales
                .calls
                .missing
                .iter()
                .map(|k| k.to_string())
                .collect()
        } else {
            Vec::new()
        },
        whatsapp_real: config.whatsapp_provider == WhatsAppProvider::Meta,
        notify_email_on: config.notify_email_on,
        email_real: config.email_provider == EmailProvider::Ses,
        apollo_key: state.sales.apollo.client.is_some(),
        ai_key: state.assistant.gemini.is_configured(),
        ..Facts::default()
    };
    if shown(ItemId::Google) || shown(ItemId::CallingReps) || shown(ItemId::InviteTeam) {
        let (me, studio) = (p.user_id, p.studio_id);
        let (google, reps, people) = with_user_read_only(&state.db, me, async |c| {
            let google = if shown(ItemId::Google) {
                match connections::get(c, me).await? {
                    None => Google::NotConnected,
                    Some(r) if r.is_connected() => Google::Connected,
                    Some(_) => Google::NeedsReconnect,
                }
            } else {
                Google::NotConnected
            };
            let reps = if shown(ItemId::CallingReps) {
                let reps = access::sales_reps(c, studio).await?;
                let phones = softphones::list(c, studio).await?;
                let set_up = reps
                    .iter()
                    .filter(|r| {
                        phones
                            .iter()
                            .any(|s| s.user_id == r.user_id.as_uuid() && s.provider_user.is_some())
                    })
                    .count();
                (set_up, reps.len())
            } else {
                (0, 0)
            };
            let people = if shown(ItemId::InviteTeam) {
                users::list_admin(c)
                    .await?
                    .iter()
                    .filter(|u| u.side == Side::Studio && u.status == AccountStatus::Active)
                    .count()
            } else {
                0
            };
            Ok::<_, ApiError>((google, reps, people))
        })
        .await?;
        facts.google = google;
        (facts.reps_set_up, facts.reps) = reps;
        facts.active_people = people;
    }
    Ok(Json(SetupView {
        items: build(&ids, &facts),
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(checklist), components(schemas(SetupView, SetupItem)))]
pub struct Doc;
