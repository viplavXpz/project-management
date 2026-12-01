//! The admin notification page (Plan 7, S3).
//!
//! - `GET /api/admin/notify`: `settings.manage` or `users.manage`. Whether notification email
//!   is paused (and why), the bounce and complaint rates over 30 days, WhatsApp use against
//!   its daily limit, failed sends by event over 7 days and, with `users.manage` only, the
//!   people who cannot be reached (a bounced or complained address, a WhatsApp opt-out, an
//!   undeliverable number).
//!   Also what waits to go (`queue`: held and queued) and the latest admin alerts (P-9).
//! - `POST /api/admin/notify/email/resume`: `settings.manage`. Resumes paused notification
//!   email (`204`, audited `notify.email_resumed`; nothing to resume is also `204`).
//!
//! Reads send metadata only (never a composed message): `xp_app` has no column grant on it.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use db::audit::{AuditEntry, record};
use db::notify_side::WHATSAPP_UNREACHABLE_DAYS;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use notify::maintenance::{GUARD_DAYS, email_health};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, require},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/notify", get(overview))
        .route("/api/admin/notify/email/resume", post(resume_email))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailPausedView {
    pub since: String,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailStatusView {
    /// Switched on by `NOTIFY_EMAIL`.
    pub live: bool,
    pub paused: Option<EmailPausedView>,
    pub sends_30d: i64,
    pub bounces_30d: i64,
    pub complaints_30d: i64,
    /// A ratio (0.006 = 0.6%).
    pub bounce_rate: f64,
    pub complaint_rate: f64,
    /// The rates at which email is paused (half of SES's own limits).
    pub bounce_limit: f64,
    pub complaint_limit: f64,
    /// Fewer sends than this and the guard does not act.
    pub min_sends: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WhatsAppStatusView {
    /// Switched on by `NOTIFY_WHATSAPP`.
    pub live: bool,
    /// People messaged in the last 24 hours.
    pub unique_24h: i64,
    /// `WHATSAPP_DAILY_UNIQUE_LIMIT`; new people get email from 90% of it.
    pub limit: u32,
    pub templates_approved: u32,
    pub templates_total: u32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FailureCountView {
    pub event: String,
    pub channel: String,
    pub count: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnreachableReasonView {
    /// `bounce` or `complaint`.
    pub reason: String,
    pub address: Option<String>,
    pub at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnreachablePersonView {
    pub user_id: Uuid,
    pub name: String,
    pub email_suppressed: Option<UnreachableReasonView>,
    pub whatsapp_opted_out: bool,
    pub whatsapp_unreachable: bool,
}

/// Messages waiting to go (P-9): held (quiet hours, or email paused) and queued.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct QueueView {
    pub held: i64,
    pub queued: i64,
}

/// An admin alert raised lately (P-9).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecentAlertView {
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AdminNotifyView {
    pub email: EmailStatusView,
    pub whatsapp: WhatsAppStatusView,
    pub queue: QueueView,
    /// The 20 latest admin alerts, newest first.
    pub recent_alerts: Vec<RecentAlertView>,
    pub failed_7d: Vec<FailureCountView>,
    /// Only with `users.manage`.
    pub people: Option<Vec<UnreachablePersonView>>,
}

#[utoipa::path(
    get, path = "/api/admin/notify", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = AdminNotifyView), (status = 404))
)]
async fn overview(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<AdminNotifyView>, ApiError> {
    let manage = can(&p, Cap::SettingsManage, None);
    let users = can(&p, Cap::UsersManage, None);
    if !manage && !users {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let studio = p.studio_id;
    let view = with_user(&state.db, p.user_id, async |c| {
        let paused: Option<(DateTime<Utc>, Option<String>)> = sqlx::query_as(
            "select paused_at, paused_reason from app.notify_channel_state \
             where studio_id = $1 and channel = 'email' and paused_at is not null \
               and (resumed_at is null or resumed_at < paused_at)",
        )
        .bind(studio.as_uuid())
        .fetch_optional(&mut *c)
        .await?;
        let h = email_health(c, studio, now - Duration::days(GUARD_DAYS)).await?;
        let unique: i64 = sqlx::query_scalar(
            "select count(distinct user_id) from app.notify_sends \
             where studio_id = $1 and channel = 'whatsapp' and status in ('sent', 'delivered') \
               and sent_at > $2 - interval '24 hours' and sent_at <= $2",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .fetch_one(&mut *c)
        .await?;
        let failed: Vec<(String, String, i64)> = sqlx::query_as(
            "select event, channel, count(*) from app.notify_sends \
             where studio_id = $1 and status = 'failed' and final_at > $2 - interval '7 days' \
             group by event, channel order by count(*) desc, event, channel",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .fetch_all(&mut *c)
        .await?;
        let (held, queued): (i64, i64) = sqlx::query_as(
            "select count(*) filter (where status = 'held'),                     count(*) filter (where status = 'queued')              from app.notify_sends where studio_id = $1 and status in ('held', 'queued')",
        )
        .bind(studio.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        let alerts: Vec<(String, String, String, DateTime<Utc>)> =
            sqlx::query_as("select kind, title, detail, at from app.notify_recent_alerts(20)")
                .fetch_all(&mut *c)
                .await?;
        let people = if users {
            type Row = (
                Uuid,
                String,
                Option<String>,
                Option<String>,
                Option<DateTime<Utc>>,
                bool,
                bool,
            );
            let rows: Vec<Row> = sqlx::query_as(
                "select u.id, u.display_name, f.email_suppressed_reason, \
                        f.email_suppressed_address::text, f.email_suppressed_at, \
                        f.whatsapp_opted_out_at is not null, \
                        coalesce(f.whatsapp_unreachable_at > $2 - make_interval(days => $3) \
                                 and f.whatsapp_unreachable_phone is not distinct from u.phone, false) \
                 from app.notify_profiles f join app.users u on u.id = f.user_id \
                 where f.studio_id = $1 and u.status = 'active' \
                   and (f.email_suppressed_at is not null or f.whatsapp_opted_out_at is not null \
                        or coalesce(f.whatsapp_unreachable_at > $2 - make_interval(days => $3) \
                                    and f.whatsapp_unreachable_phone is not distinct from u.phone, false)) \
                 order by u.display_name, u.id",
            )
            .bind(studio.as_uuid())
            .bind(now)
            .bind(i32::try_from(WHATSAPP_UNREACHABLE_DAYS).unwrap_or(30))
            .fetch_all(&mut *c)
            .await?;
            Some(
                rows.into_iter()
                    .map(
                        |(user_id, name, reason, address, at, opted_out, unreachable)| {
                            UnreachablePersonView {
                                user_id,
                                name,
                                email_suppressed: reason.zip(at).map(|(reason, at)| {
                                    UnreachableReasonView {
                                        reason,
                                        address,
                                        at: instant(at),
                                    }
                                }),
                                whatsapp_opted_out: opted_out,
                                whatsapp_unreachable: unreachable,
                            }
                        },
                    )
                    .collect(),
            )
        } else {
            None
        };
        let cfg = &state.config;
        let total = domain::notify::templates::ALL.len();
        let approved = domain::notify::templates::ALL
            .iter()
            .filter(|t| cfg.whatsapp_approved_templates.iter().any(|a| a == t.name))
            .count();
        Ok::<_, ApiError>(AdminNotifyView {
            email: EmailStatusView {
                live: cfg.notify_email_on,
                paused: paused.map(|(at, reason)| EmailPausedView {
                    since: instant(at),
                    reason,
                }),
                sends_30d: h.sends,
                bounces_30d: h.bounces,
                complaints_30d: h.complaints,
                bounce_rate: h.bounce_rate,
                complaint_rate: h.complaint_rate,
                bounce_limit: notify::maintenance::BOUNCE_LIMIT,
                complaint_limit: notify::maintenance::COMPLAINT_LIMIT,
                min_sends: notify::maintenance::GUARD_MIN_SENDS,
            },
            whatsapp: WhatsAppStatusView {
                live: cfg.notify_whatsapp_on,
                unique_24h: unique,
                limit: cfg.whatsapp_daily_unique_limit,
                templates_approved: u32::try_from(approved).unwrap_or(0),
                templates_total: u32::try_from(total).unwrap_or(0),
            },
            queue: QueueView { held, queued },
            recent_alerts: alerts
                .into_iter()
                .map(|(kind, title, detail, at)| RecentAlertView {
                    kind,
                    title,
                    detail: (!detail.is_empty()).then_some(detail),
                    at: instant(at),
                })
                .collect(),
            failed_7d: failed
                .into_iter()
                .map(|(event, channel, count)| FailureCountView {
                    event,
                    channel,
                    count,
                })
                .collect(),
            people,
        })
    })
    .await?;
    Ok(Json(view))
}

#[utoipa::path(
    post, path = "/api/admin/notify/email/resume", tag = "admin",
    security(("session" = [])),
    responses((status = 204), (status = 404))
)]
async fn resume_email(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Response, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let now = state.clock.now();
    let studio = p.studio_id;
    with_user(&state.db, p.user_id, async |c| {
        let resumed = sqlx::query(
            "update app.notify_channel_state \
             set resumed_at = $2, resumed_by = $3, updated_at = now() \
             where studio_id = $1 and channel = 'email' and paused_at is not null \
               and (resumed_at is null or resumed_at < paused_at)",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .bind(p.user_id.as_uuid())
        .execute(&mut *c)
        .await?
        .rows_affected();
        if resumed > 0 {
            record(
                c,
                AuditEntry {
                    actor: Some(p.user_id),
                    preview_of: p.preview_of,
                    action: "notify.email_resumed",
                    target_type: "studio",
                    target_id: Some(studio.as_uuid()),
                    data: json!({ "channel": "email" }),
                    at: now,
                },
            )
            .await?;
        }
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(overview, resume_email),
    components(schemas(
        AdminNotifyView,
        QueueView,
        RecentAlertView,
        EmailStatusView,
        EmailPausedView,
        WhatsAppStatusView,
        FailureCountView,
        UnreachablePersonView,
        UnreachableReasonView
    ))
)]
pub struct Doc;
