//! The client home (Plan 6 S4, D15, D16, D19).
//!
//! `GET /api/me/home` (client only; read-only): one read-only transaction answers
//! - `needs_you`: every item waiting on the client across their active projects, in the
//!   cross-project order (D4), each exactly as `GET /api/projects/{id}/progress` serves it;
//! - `projects`: every non-archived project the person is an active member of and may view
//!   (`can(ProjectView)`, gate S-1: RLS alone is not the rule), most recently active first, each with its progress line, the number of items waiting and whether it is
//!   `detailed`;
//! - `recent`: the newest 5 history entries across those projects, each with its project.
//!
//! The per-project loaders are reused, so the rules live once (draft-plan privacy, review
//! states, history). Beyond [`DETAIL_LIMIT`] projects the rest come as plain entries
//! (`detailed: false`, no steps) and `truncated` is set (D19). A studio caller, signed in or
//! previewing, gets the identical `404`: the studio has its own Projects home (D1). A preview
//! of a client person sees that person's home; draft counts never reach a preview.
//! Name, health, delivery date and rounds come from `GET /api/projects`, joined by the page.

use std::collections::HashMap;

use axum::{Json, Router, extract::State, routing::get};
use chrono::NaiveDate;
use db::tx::with_user_read_only;
use domain::can::can;
use domain::capability::Cap;
use domain::needs_you::{needs, powers_of, sort_needs};
use domain::planning::today_ist;
use domain::principal::Side;
use domain::progress::{ProgressStep, progress_steps};
use domain::schedule::Calendar;
use domain::urgency::late_first;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::client_progress::{BarCtx, NeedItem, agreed_delivery, need_item, read_timeout},
    routes::history::{HistoryEntryClient, client_entry},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/me/home", get(home))
}

/// Projects with full detail (D19).
pub const DETAIL_LIMIT: usize = 30;
/// Entries under "Recent decisions".
const RECENT: usize = 5;

/// One project card's server side: the progress line and the count of items waiting.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HomeProjectView {
    pub project_id: Uuid,
    /// Empty when the project is not `detailed`.
    pub steps: Vec<ProgressStep>,
    /// Items waiting on the client in this project, of every kind; the page words them from
    /// `needs_you`.
    pub needs: u32,
    /// `false` beyond the 30 most recently active projects: no steps, no items (D19).
    pub detailed: bool,
    /// The day final files were last released to people who may download them. Absent when there
    /// are none (or the project is not `detailed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_ready_on: Option<NaiveDate>,
}

/// One of the newest decisions across projects.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecentEntry {
    pub project_id: Uuid,
    pub project_name: String,
    pub entry: HistoryEntryClient,
}

/// The client home.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientHome {
    /// The IST day the answer was computed for.
    pub today: NaiveDate,
    pub first_name: String,
    pub needs_you: Vec<NeedItem>,
    /// More projects than the 30 with detail: the others have no progress line.
    pub truncated: bool,
    pub projects: Vec<HomeProjectView>,
    pub recent: Vec<RecentEntry>,
}

/// The first word of a display name ("Maya Rao" gives "Maya").
fn first_name(display: &str) -> String {
    display
        .split_whitespace()
        .next()
        .unwrap_or(display)
        .to_string()
}

#[utoipa::path(
    get, path = "/api/me/home", tag = "client",
    security(("session" = [])),
    responses((status = 200, body = ClientHome), (status = 401, description = "signed_out"), (status = 404, description = "studio callers"))
)]
async fn home(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<ClientHome>, ApiError> {
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    let today = today_ist(state.clock.now());
    let (name, loaded, contacts, colleagues, finals, working) =
        with_user_read_only(&state.db, p.user_id, async |c| {
            read_timeout(c).await?;
            let name = db::users::display_name(c, p.user_id)
                .await?
                .unwrap_or_default();
            let loaded = db::client_progress::home_projects(c, DETAIL_LIMIT, &p).await?;
            // Only a recorded decision can name the contact (`ApprovalHow`).
            let ids: Vec<_> = loaded
                .detailed
                .iter()
                .filter(|h| h.recent.iter().any(|r| r.on_behalf.is_some()))
                .map(|h| h.id)
                .collect();
            let contacts = db::contact::recording_contacts(c, &ids).await?;
            let shown: Vec<_> = loaded.detailed.iter().map(|h| h.id).collect();
            let colleagues = db::client_progress::colleagues_many(c, &shown).await?;
            let finals = db::client_progress::finals_released_many(c, &shown).await?;
            // One studio per caller: the first project's calendar is everyone's.
            let working = match loaded.detailed.first() {
                Some(first) => db::client_progress::studio_working_days(c, first.id).await?,
                None => (Vec::new(), Vec::new()),
            };
            Ok::<_, sqlx::Error>((name, loaded, contacts, colleagues, finals, working))
        })
        .await?;
    let truncated = loaded.truncated();

    let mut waiting = Vec::new();
    let mut modes = HashMap::new();
    let mut deliveries = HashMap::new();
    let mut projects = Vec::new();
    let mut recent = Vec::new();
    for h in loaded.detailed {
        let powers = powers_of(&p, h.id, h.needs.send_mode);
        let items = needs(&h.needs, powers);
        projects.push(HomeProjectView {
            project_id: h.id.as_uuid(),
            steps: progress_steps(h.milestones.iter().map(|m| (m.name.as_str(), m.status))),
            needs: u32::try_from(items.len()).unwrap_or(u32::MAX),
            detailed: true,
            files_ready_on: finals
                .get(&h.id.as_uuid())
                .copied()
                .filter(|_| can(&p, Cap::FinalDownload, Some(h.id))),
        });
        modes.insert(h.id, h.needs.send_mode);
        deliveries.insert(
            h.id,
            agreed_delivery(h.milestones.iter().map(|m| (m.kind, m.agreed, m.due_date))),
        );
        waiting.extend(items);
        for row in h.recent {
            recent.push((h.id, h.name.clone(), row));
        }
    }
    sort_needs(&mut waiting);
    // Newest first across projects, the order of one project's history (day, instant, id).
    recent.sort_by(|a, b| {
        (b.2.happened_on, b.2.at, b.2.id.as_uuid()).cmp(&(
            a.2.happened_on,
            a.2.at,
            a.2.id.as_uuid(),
        ))
    });
    let recent = recent
        .into_iter()
        .take(RECENT)
        .map(|(id, project_name, row)| {
            client_entry(row, contacts.get(&id.as_uuid()), p.user_id).map(|entry| RecentEntry {
                project_id: id.as_uuid(),
                project_name,
                entry,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (id, _) in loaded.plain {
        projects.push(HomeProjectView {
            project_id: id.as_uuid(),
            steps: Vec::new(),
            needs: 0,
            detailed: false,
            files_ready_on: None,
        });
    }
    let cal = Calendar {
        weekdays: &working.0,
        holidays: &working.1,
    };
    Ok(Json(ClientHome {
        today,
        first_name: first_name(&name),
        needs_you: {
            let mut list: Vec<NeedItem> = waiting
                .into_iter()
                .map(|n| {
                    let mode = modes.get(&n.project).copied().unwrap_or_default();
                    let people = colleagues.get(&n.project.as_uuid());
                    let bar = BarCtx {
                        today,
                        cal,
                        delivery: deliveries.get(&n.project).copied().flatten(),
                    };
                    need_item(n, &p, mode, people.map_or(&[], Vec::as_slice), &bar)
                })
                .collect();
            // What is late comes first (the approved home); the rest keeps its order.
            late_first(&mut list, |i| i.urgency.as_ref());
            list
        },
        truncated,
        projects,
        recent,
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(home),
    components(schemas(ClientHome, HomeProjectView, RecentEntry))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::first_name;

    #[test]
    fn first_name_is_the_first_word() {
        assert_eq!(first_name("Maya Rao"), "Maya");
        assert_eq!(first_name("  Riya "), "Riya");
        assert_eq!(first_name("Dev"), "Dev");
        assert_eq!(first_name(""), "");
    }
}
