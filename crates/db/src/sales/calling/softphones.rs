//! The reps' softphones: who is set up for calling, switched on, and ready.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::calling::RepCalling;
use sqlx::PgConnection;
use uuid::Uuid;

/// How long a ready phone counts as ready without a new word from its tab.
pub const READY_MINUTES: i64 = 10;

/// One `app.sales_softphones` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SoftphoneRow {
    pub user_id: Uuid,
    pub studio_id: Uuid,
    pub provider_user: Option<String>,
    pub sip_id: Option<String>,
    pub mobile_e164: Option<String>,
    pub enabled: bool,
    pub ready_until: Option<DateTime<Utc>>,
    pub warning: Option<String>,
    pub updated_at: DateTime<Utc>,
}

const COLS: &str = "user_id, studio_id, provider_user, sip_id, mobile_e164, enabled, ready_until, warning, updated_at";

impl SoftphoneRow {
    /// As the calling rules see the rep (calls in progress and pending wrap-ups are added by
    /// the caller).
    pub fn calling(&self, now: DateTime<Utc>) -> RepCalling {
        RepCalling {
            user: self.user_id,
            enabled: self.enabled && self.provider_user.is_some(),
            ready: self.enabled && self.ready_until.is_some_and(|t| t > now),
            provider_user: self.provider_user.clone(),
            sip_id: self.sip_id.clone(),
            mobile: self.mobile_e164.clone(),
            call_in_progress: false,
            wrap_up_pending_for: None,
        }
    }
}

/// The rep's softphone, when visible.
pub async fn get(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<SoftphoneRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_softphones where user_id = $1"
    ))
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Every softphone of the studio (calling admin or system context).
pub async fn list(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<Vec<SoftphoneRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_softphones where studio_id = $1"
    ))
    .bind(studio.as_uuid())
    .fetch_all(conn)
    .await
}

/// Record a set-up at the provider.
pub async fn provisioned(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    provider_user: &str,
    sip_id: Option<&str>,
    warning: Option<&str>,
    now: DateTime<Utc>,
) -> Result<SoftphoneRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "insert into app.sales_softphones (user_id, studio_id, provider_user, sip_id, warning, updated_at) \
         values ($1, $2, $3, $4, $5, $6) \
         on conflict (user_id) do update set provider_user = excluded.provider_user, \
           sip_id = case when excluded.provider_user is distinct from app.sales_softphones.provider_user \
             then excluded.sip_id else coalesce(excluded.sip_id, app.sales_softphones.sip_id) end, \
           warning = excluded.warning, updated_at = excluded.updated_at \
         returning {COLS}"
    ))
    .bind(user.as_uuid())
    .bind(studio.as_uuid())
    .bind(provider_user)
    .bind(sip_id)
    .bind(warning)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// Switch calling on or off for the rep, and set their mobile (`Some(None)` clears it).
pub async fn set(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    enabled: bool,
    mobile: Option<Option<&str>>,
    now: DateTime<Utc>,
) -> Result<SoftphoneRow, sqlx::Error> {
    let (set_mobile, mobile) = match mobile {
        Some(m) => (true, m),
        None => (false, None),
    };
    sqlx::query_as(&format!(
        "insert into app.sales_softphones (user_id, studio_id, enabled, mobile_e164, updated_at) \
         values ($1, $2, $3, $5, $6) \
         on conflict (user_id) do update set enabled = excluded.enabled, \
           mobile_e164 = case when $4 then excluded.mobile_e164 else app.sales_softphones.mobile_e164 end, \
           ready_until = case when excluded.enabled then app.sales_softphones.ready_until end, \
           updated_at = excluded.updated_at \
         returning {COLS}"
    ))
    .bind(user.as_uuid())
    .bind(studio.as_uuid())
    .bind(enabled)
    .bind(set_mobile)
    .bind(mobile)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// The signed-in rep's phone tab is ready until `until`, or went away (`None`). False when
/// calling is not switched on for them.
pub async fn ready(
    conn: &mut PgConnection,
    until: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.sales_softphone_ready($1, $2)")
        .bind(until)
        .bind(now)
        .fetch_one(conn)
        .await
}

/// The rep's calling state, with their calls in progress and pending wrap-ups.
pub async fn rep_calling(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<RepCalling, sqlx::Error> {
    let mut rep = match get(conn, user).await? {
        Some(row) => row.calling(now),
        None => RepCalling {
            user: user.as_uuid(),
            ..Default::default()
        },
    };
    let (busy, pending) = super::rep_open_calls(conn, user, now).await?;
    rep.call_in_progress = busy;
    rep.wrap_up_pending_for = pending;
    Ok(rep)
}
