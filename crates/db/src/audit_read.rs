//! The audit viewer's read side (Plan 8, H2): one filtered, keyset-paginated query over
//! `app.audit_events`. Row-level security already limits the log to studio users of the studio,
//! so a client context reads nothing; the API gates the screen with `audit.view`.
//!
//! * Days are IST days (`from` 00:00 inclusive to the day after `to` 00:00 exclusive).
//! * Pages are keyset pages on `(at, id)` newest first, so rows inserted between two page loads
//!   never shift a page.
//! * [`group_of`] is the one place that maps an action key to a viewer group (a prefix map).
//!   Every group names its action keys either exactly or by their first segment; a segment that
//!   is split between groups (`project`, `milestone`, `task`, `version`) is never listed as a
//!   segment, only by exact keys, so each action belongs to exactly one group.

use chrono::{DateTime, Duration, FixedOffset, NaiveDate, TimeZone, Utc};
use domain::ids::{OnBehalfId, ProjectId, UserId};
use domain::on_behalf::Channel;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

/// The most the viewer asks for in one query.
pub const MAX_RANGE_DAYS: i64 = 366;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionGroup {
    Plans,
    Dates,
    Review,
    Files,
    People,
    Preview,
    Notifications,
    Privacy,
    Ops,
    Schedule,
    Other,
}

impl ActionGroup {
    pub const ALL: [ActionGroup; 11] = [
        ActionGroup::Plans,
        ActionGroup::Dates,
        ActionGroup::Review,
        ActionGroup::Files,
        ActionGroup::People,
        ActionGroup::Preview,
        ActionGroup::Notifications,
        ActionGroup::Privacy,
        ActionGroup::Ops,
        ActionGroup::Schedule,
        ActionGroup::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ActionGroup::Plans => "plans",
            ActionGroup::Dates => "dates",
            ActionGroup::Review => "review",
            ActionGroup::Files => "files",
            ActionGroup::People => "people",
            ActionGroup::Preview => "preview",
            ActionGroup::Notifications => "notifications",
            ActionGroup::Privacy => "privacy",
            ActionGroup::Ops => "ops",
            ActionGroup::Schedule => "schedule",
            ActionGroup::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        ActionGroup::ALL.into_iter().find(|g| g.as_str() == text)
    }

    /// `(exact action keys, first segments)` of the group. `Other` has none: it is whatever no
    /// other group claims.
    fn matchers(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            ActionGroup::Plans => (
                &[
                    "project.created",
                    "project.updated",
                    "project.archived",
                    "project.unarchived",
                    "project.contact_set",
                    "milestone.created",
                    "milestone.deleted",
                    "milestone.reordered",
                    "task.created",
                    "task.deleted",
                ],
                &["plan", "template", "studio_note"],
            ),
            ActionGroup::Dates => (&[], &["date_change", "calendar", "delay_flag"]),
            ActionGroup::Review => (
                &["milestone.status", "version.approved"],
                &[
                    "comment",
                    "comments",
                    "conflict",
                    "round",
                    "extra_round",
                    "items",
                    "verdicts",
                    "review",
                    "qc",
                ],
            ),
            ActionGroup::Files => (
                &[
                    "project.media_settings_changed",
                    "project.media_deleted",
                    "project.media_restored",
                    "project.sharing_changed",
                    "version.created",
                    "version.updated",
                    "version.deleted",
                    "version.released",
                    "version.share_failed",
                    "version.share_requested",
                    "version.share_undone",
                    "version.shared",
                    "version.unshared",
                    "version.uploads_stopped",
                    "version.withdrawn",
                ],
                &["file", "brief", "slot", "model_view", "watermark"],
            ),
            ActionGroup::People => (
                &[
                    "project_member.guest_added",
                    "project_member.released",
                    "project_member.removed",
                    "project_member.role_changed",
                ],
                &["user", "role", "invitation", "company", "bootstrap"],
            ),
            ActionGroup::Preview => (&[], &["preview"]),
            ActionGroup::Notifications => {
                (&[], &["notification", "notification_prefs", "whatsapp"])
            }
            ActionGroup::Privacy => (&[], &["privacy", "export", "history"]),
            ActionGroup::Ops => (&[], &["job", "ops", "watchdog", "alert"]),
            ActionGroup::Schedule => (
                &[
                    "milestone.updated",
                    "milestone.assigned",
                    "task.updated",
                    "task.status",
                ],
                &["schedule"],
            ),
            ActionGroup::Other => (&[], &[]),
        }
    }
}

fn first_segment(action: &str) -> &str {
    action.split('.').next().unwrap_or(action)
}

/// The viewer group of an action key.
pub fn group_of(action: &str) -> ActionGroup {
    let seg = first_segment(action);
    for g in ActionGroup::ALL {
        let (exact, segs) = g.matchers();
        if exact.contains(&action) || segs.contains(&seg) {
            return g;
        }
    }
    ActionGroup::Other
}

fn all_matchers() -> (Vec<String>, Vec<String>) {
    let mut exact = Vec::new();
    let mut segs = Vec::new();
    for g in ActionGroup::ALL {
        let (e, s) = g.matchers();
        exact.extend(e.iter().map(|x| x.to_string()));
        segs.extend(s.iter().map(|x| x.to_string()));
    }
    (exact, segs)
}

#[derive(Debug, Clone)]
pub struct AuditFilter {
    /// First IST day (inclusive).
    pub from: NaiveDate,
    /// Last IST day (inclusive).
    pub to: NaiveDate,
    pub actor: Option<UserId>,
    pub project: Option<ProjectId>,
    /// Empty means every group.
    pub groups: Vec<ActionGroup>,
    /// Only entries that carry `data.on_behalf` ("Recorded for the client").
    pub recorded_only: bool,
    /// `data->>'source'`, for example `schedule` or `my_work`.
    pub source: Option<String>,
    /// Keyset cursor: rows strictly older than `(at, id)`.
    pub before: Option<(DateTime<Utc>, i64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OnBehalfAudit {
    pub record: OnBehalfId,
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct AuditRow {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub actor: Option<(UserId, String)>,
    pub preview_of: Option<(UserId, String)>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<Uuid>,
    /// `(id, code, name)`.
    pub project: Option<(ProjectId, String, String)>,
    pub on_behalf: Option<OnBehalfAudit>,
    pub data: serde_json::Value,
    /// Made by a change card of the AI helper the person confirmed (migration 0083).
    pub via_assistant: bool,
}

fn ist() -> FixedOffset {
    FixedOffset::east_opt(5 * 3600 + 1800).expect("IST offset")
}

/// The UTC instant an IST day starts.
pub fn ist_day_start(day: NaiveDate) -> DateTime<Utc> {
    ist()
        .from_local_datetime(&day.and_hms_opt(0, 0, 0).expect("midnight"))
        .single()
        .expect("IST has no gaps")
        .with_timezone(&Utc)
}

/// Whether `from..=to` is a usable range: ordered and at most [`MAX_RANGE_DAYS`] days.
pub fn range_ok(from: NaiveDate, to: NaiveDate) -> bool {
    to >= from && (to - from).num_days() < MAX_RANGE_DAYS
}

fn on_behalf_of(data: &serde_json::Value) -> Option<OnBehalfAudit> {
    let o = data.get("on_behalf")?;
    Some(OnBehalfAudit {
        record: OnBehalfId::from(o.get("id")?.as_str()?.parse::<Uuid>().ok()?),
        via: Channel::parse(o.get("via")?.as_str()?)?,
        agreed_on: o.get("agreed_on")?.as_str()?.parse().ok()?,
        note: o.get("note")?.as_str()?.to_owned(),
    })
}

const PAGE_SQL: &str = "\
select e.id, e.at, e.actor_user_id, au.display_name as actor_name, \
       e.preview_of, pu.display_name as preview_name, \
       e.action, e.target_type, e.target_id, \
       e.project_id, p.code as project_code, p.name as project_name, e.data, \
       e.via_assistant \
  from app.audit_events e \
  left join app.users au on au.id = e.actor_user_id and au.studio_id = e.studio_id \
  left join app.users pu on pu.id = e.preview_of and pu.studio_id = e.studio_id \
  left join app.projects p on p.id = e.project_id and p.studio_id = e.studio_id \
 where e.studio_id = (select app.current_studio_id()) \
   and e.at >= $1 and e.at < $2 \
   and ($3::uuid is null or e.actor_user_id = $3) \
   and ($4::uuid is null or e.project_id = $4) \
   and (not $5 or e.data ? 'on_behalf') \
   and ($6::text is null or e.data ->> 'source' = $6) \
   and ($7::timestamptz is null or (e.at, e.id) < ($7, $8)) \
   and (not $9 \
        or e.action = any($10) or split_part(e.action, '.', 1) = any($11) \
        or ($12 and not (e.action = any($13) or split_part(e.action, '.', 1) = any($14)))) \
 order by e.at desc, e.id desc \
 limit $15";

/// One page of at most `limit` rows, newest first.
pub async fn page(
    conn: &mut PgConnection,
    f: &AuditFilter,
    limit: i64,
) -> Result<Vec<AuditRow>, sqlx::Error> {
    // A generic cached plan would ignore which optional predicates are bound.
    sqlx::query("set local plan_cache_mode = force_custom_plan")
        .execute(&mut *conn)
        .await?;
    sqlx::query("set local statement_timeout = '5s'")
        .execute(&mut *conn)
        .await?;

    let mut exact: Vec<String> = Vec::new();
    let mut segs: Vec<String> = Vec::new();
    for g in &f.groups {
        let (e, s) = g.matchers();
        exact.extend(e.iter().map(|x| x.to_string()));
        segs.extend(s.iter().map(|x| x.to_string()));
    }
    let (all_exact, all_segs) = all_matchers();
    let from = ist_day_start(f.from);
    let to = ist_day_start(f.to) + Duration::days(1);

    let rows = sqlx::query(PAGE_SQL)
        .bind(from)
        .bind(to)
        .bind(f.actor.map(|u| u.as_uuid()))
        .bind(f.project.map(|p| p.as_uuid()))
        .bind(f.recorded_only)
        .bind(f.source.as_deref())
        .bind(f.before.map(|b| b.0))
        .bind(f.before.map(|b| b.1).unwrap_or(0))
        .bind(!f.groups.is_empty())
        .bind(exact)
        .bind(segs)
        .bind(f.groups.contains(&ActionGroup::Other))
        .bind(all_exact)
        .bind(all_segs)
        .bind(limit)
        .fetch_all(&mut *conn)
        .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let actor_id: Option<Uuid> = r.try_get("actor_user_id")?;
        let actor_name: Option<String> = r.try_get("actor_name")?;
        let preview_id: Option<Uuid> = r.try_get("preview_of")?;
        let preview_name: Option<String> = r.try_get("preview_name")?;
        let project_id: Option<Uuid> = r.try_get("project_id")?;
        let code: Option<String> = r.try_get("project_code")?;
        let name: Option<String> = r.try_get("project_name")?;
        let data: serde_json::Value = r.try_get("data")?;
        out.push(AuditRow {
            id: r.try_get("id")?,
            at: r.try_get("at")?,
            actor: actor_id.map(|id| {
                (
                    UserId::from(id),
                    actor_name.unwrap_or_else(|| "Former user".to_owned()),
                )
            }),
            preview_of: preview_id.map(|id| {
                (
                    UserId::from(id),
                    preview_name.unwrap_or_else(|| "Former user".to_owned()),
                )
            }),
            action: r.try_get("action")?,
            target_type: r.try_get("target_type")?,
            target_id: r.try_get("target_id")?,
            project: project_id.map(|id| {
                (
                    ProjectId::from(id),
                    code.unwrap_or_default(),
                    name.unwrap_or_default(),
                )
            }),
            on_behalf: on_behalf_of(&data),
            data,
            via_assistant: r.try_get("via_assistant")?,
        });
    }
    Ok(out)
}
