//! Reads for the notification service (Plan 7), on an `xp_notifier` connection (no RLS user
//! context; the role's `notifier_select` policies decide what is visible).
//!
//! [`load_principals`] builds exactly what [`crate::principal_loader::load_principal`] builds
//! for the same users (parity test `principals_match_principal_loader`), so recipients are
//! `domain::can` over the same principals the API uses.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, NaiveDate, Utc};
use domain::capability::{Cap, CapSet};
use domain::clock::end_of_day_ist;
use domain::ids::{ProjectId, RoleId, StudioId, UserId};
use domain::notify::catalogue::{Category, Channel};
use domain::principal::{Principal, ProjectScope, RoleGrant, Side};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::users::parse_side;

/// How long a Meta "undeliverable" (131026) keeps WhatsApp off for a number (D16).
pub const WHATSAPP_UNREACHABLE_DAYS: i64 = 30;

/// (user, role, is_freelancer, access_ends_on, project_scope).
type StudioRow = (Uuid, Uuid, bool, Option<NaiveDate>, Option<String>);

/// The principals of `users` that `load_principal` would return (`None` users are left out:
/// unknown, not active, a studio user without a studio role, a freelancer whose access
/// ended). `preview_of` is always `None`. Sorted by user id.
pub async fn load_principals(
    conn: &mut PgConnection,
    users: &[UserId],
    now: DateTime<Utc>,
) -> Result<Vec<Principal>, sqlx::Error> {
    if users.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Uuid> = users.iter().map(|u| u.as_uuid()).collect();
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select id, studio_id, side from app.users where id = any($1) and status = 'active'",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;

    // Studio side: membership and role (the role on the studio side of the user's studio).
    let studio_rows: Vec<StudioRow> = sqlx::query_as(
        "select m.user_id, m.role_id, m.is_freelancer, m.access_ends_on, r.project_scope \
         from app.studio_memberships m \
         join app.users u on u.id = m.user_id and u.studio_id = m.studio_id \
         join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
         where m.user_id = any($1) and r.side = 'studio'",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let role_ids: Vec<Uuid> = studio_rows.iter().map(|r| r.1).collect();
    let cap_rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select role_id, cap_key from app.role_capabilities where role_id = any($1)",
    )
    .bind(&role_ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut role_caps: HashMap<Uuid, CapSet> = HashMap::new();
    for (role, key) in cap_rows {
        let set = role_caps.entry(role).or_default();
        if let Some(cap) = Cap::from_key(&key) {
            set.insert(cap);
        }
    }
    let member_rows: Vec<(Uuid, Uuid, bool, bool)> =
        sqlx::query_as(crate::principal_loader::MEMBERSHIPS)
            .bind(&ids)
            .fetch_all(&mut *conn)
            .await?;
    let mut studio_projects: HashMap<Uuid, Vec<(Uuid, bool, bool)>> = HashMap::new();
    for (user, project, guest, leads) in member_rows {
        studio_projects
            .entry(user)
            .or_default()
            .push((project, guest, leads));
    }
    let studio_by_user: HashMap<Uuid, (Uuid, bool, Option<NaiveDate>, Option<String>)> =
        studio_rows
            .into_iter()
            .map(|(u, role, free, ends, scope)| (u, (role, free, ends, scope)))
            .collect();

    // Client side: active memberships with a client role, and that role's capabilities.
    let client_rows: Vec<(Uuid, Uuid, Uuid, Option<String>)> = sqlx::query_as(
        "select pm.user_id, pm.project_id, pm.role_id, rc.cap_key \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id \
         left join app.role_capabilities rc on rc.role_id = r.id \
         where pm.user_id = any($1) and pm.status = 'active' and r.side = 'client'",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut client_members: HashMap<Uuid, HashMap<ProjectId, RoleGrant>> = HashMap::new();
    for (user, project, role, cap) in client_rows {
        let grant = client_members
            .entry(user)
            .or_default()
            .entry(ProjectId(project))
            .or_insert_with(|| RoleGrant {
                role_id: RoleId(role),
                caps: CapSet::new(),
                scope: ProjectScope::Assigned,
            });
        if let Some(cap) = cap.as_deref().and_then(Cap::from_key) {
            grant.caps.insert(cap);
        }
    }

    let mut out = BTreeMap::new();
    for (id, studio, side) in rows {
        let Some(side) = parse_side(&side) else {
            continue;
        };
        let principal = match side {
            Side::Studio => {
                let Some((role, free, ends, scope)) = studio_by_user.get(&id) else {
                    continue;
                };
                if *free {
                    match ends {
                        Some(day) if now <= end_of_day_ist(*day) => {}
                        _ => continue,
                    }
                }
                let scope = match scope.as_deref() {
                    Some("all") => ProjectScope::All,
                    Some("assigned") => ProjectScope::Assigned,
                    _ => continue,
                };
                let grant = RoleGrant {
                    role_id: RoleId(*role),
                    caps: role_caps.get(role).cloned().unwrap_or_default(),
                    scope,
                };
                let memberships = studio_projects
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|(p, guest, leads)| {
                        (
                            ProjectId(*p),
                            crate::principal_loader::project_grant(&grant, *guest, *leads),
                        )
                    })
                    .collect();
                Principal {
                    user_id: UserId(id),
                    studio_id: StudioId(studio),
                    side: Side::Studio,
                    studio_role: Some(grant),
                    memberships,
                    preview_of: None,
                    sales_role: None,
                }
            }
            Side::Client => Principal {
                user_id: UserId(id),
                studio_id: StudioId(studio),
                side: Side::Client,
                studio_role: None,
                memberships: client_members.remove(&id).unwrap_or_default(),
                preview_of: None,
                sales_role: None,
            },
        };
        out.insert(id, principal);
    }
    Ok(out.into_values().collect())
}

/// Whether `p` reaches `project`: a studio role reaching every project or an active
/// membership of it.
pub fn reaches(p: &Principal, project: ProjectId) -> bool {
    match p.side {
        Side::Studio => {
            p.studio_role
                .as_ref()
                .is_some_and(|r| r.scope == ProjectScope::All)
                || p.memberships.contains_key(&project)
        }
        Side::Client => p.memberships.contains_key(&project),
    }
}

/// The candidates of a project: active studio users whose role reaches it and its active client
/// members, as principals (invited members, removed members, deactivated users and ended
/// freelancers are never candidates). Sorted by user id.
pub async fn principals_for_project(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<Principal>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select u.id from app.users u \
         join app.projects p on p.id = $1 and p.studio_id = u.studio_id \
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id and r.side = 'studio' \
         where u.status = 'active' and u.side = 'studio' \
           and (r.project_scope = 'all' or exists ( \
                select 1 from app.project_members pm \
                where pm.project_id = p.id and pm.user_id = u.id and pm.status = 'active')) \
         union \
         select pm.user_id from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         where pm.project_id = $1 and pm.status = 'active' and u.status = 'active' \
           and u.side = 'client'",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<UserId> = ids.into_iter().map(UserId).collect();
    let all = load_principals(conn, &ids, now).await?;
    Ok(all.into_iter().filter(|p| reaches(p, project)).collect())
}

/// A project's client contact (Plan 6 S2) as the notifier needs it: the person and their email,
/// only while they may be the contact (`app.notify_project_contact`, the studio-side twin of
/// Plan 6's `app.project_contact`).
pub async fn project_contact(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(UserId, Option<String>)>, sqlx::Error> {
    let row: Option<(Uuid, Option<String>)> =
        sqlx::query_as("select user_id, email from app.notify_project_contact($1)")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(u, e)| (UserId(u), e)))
}

/// The studio person a project's client emails are signed by and replied to: the contact, else
/// whoever started the project, else an Admin (UX review 11.1/11.6, migration 0102). Name and
/// email.
pub async fn project_signer(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(String, Option<String>)>, sqlx::Error> {
    sqlx::query_as("select display_name, email from app.notify_project_signer($1)")
        .bind(project.as_uuid())
        .fetch_optional(conn)
        .await
}

/// Every active studio principal of `studio` (for studio-global rules: the digest, alerts,
/// double-booking). Sorted by user id.
pub async fn studio_principals(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<Vec<Principal>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.users where studio_id = $1 and side = 'studio' and status = 'active'",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<UserId> = ids.into_iter().map(UserId).collect();
    load_principals(conn, &ids, now).await
}

/// How to reach a person, and what they muted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub user: UserId,
    pub side: Side,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// The stored IANA zone (`domain::notify::quiet::time_zone` falls back to IST).
    pub tz: Option<String>,
    pub whatsapp_opted_out: bool,
    /// The first-sign-in WhatsApp notice was shown (D6): WhatsApp may be used.
    pub whatsapp_informed: bool,
    /// Meta reported the current number undeliverable in the last 30 days.
    pub whatsapp_unreachable: bool,
    /// The current address bounced or complained (D15).
    pub email_suppressed: bool,
    /// Explicit switches; no entry means on.
    pub prefs: Vec<(Category, Channel, bool)>,
}

impl Contact {
    /// Whether the person's switch for (category, channel) is on (no row = on).
    pub fn pref(&self, category: Category, channel: Channel) -> bool {
        self.prefs
            .iter()
            .find(|(c, ch, _)| *c == category && *ch == channel)
            .is_none_or(|(_, _, on)| *on)
    }

    /// The first word of the display name (wording greets people by it).
    pub fn first_name(&self) -> &str {
        self.name.split_whitespace().next().unwrap_or(&self.name)
    }
}

type ContactRow = (
    Uuid,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
);

/// The contacts of `users` (unknown users are left out), sorted by user id. `now` decides
/// whether an "unreachable" mark has expired.
pub async fn contacts(
    conn: &mut PgConnection,
    users: &[UserId],
    now: DateTime<Utc>,
) -> Result<Vec<Contact>, sqlx::Error> {
    if users.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<Uuid> = users.iter().map(|u| u.as_uuid()).collect();
    let rows: Vec<ContactRow> = sqlx::query_as(
        "select u.id, u.side, u.display_name, u.email::text, u.phone, p.time_zone, \
                coalesce(p.whatsapp_opted_out_at, t.at), p.whatsapp_informed_at, \
                p.whatsapp_unreachable_at, p.whatsapp_unreachable_phone, p.email_suppressed_at, \
                p.email_suppressed_address::text \
         from app.users u left join app.notify_profiles p on p.user_id = u.id \
         left join app.notify_whatsapp_tombstones t on t.studio_id = u.studio_id \
              and u.phone is not null and t.phone_sha256 = app.notify_phone_hash(u.phone) \
         where u.id = any($1) order by u.id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let pref_rows: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "select user_id, category, channel, enabled from app.notify_prefs where user_id = any($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut prefs: HashMap<Uuid, Vec<(Category, Channel, bool)>> = HashMap::new();
    for (user, category, channel, on) in pref_rows {
        if let (Some(c), Some(ch)) = (Category::parse(&category), Channel::parse(&channel)) {
            prefs.entry(user).or_default().push((c, ch, on));
        }
    }
    let mut out = Vec::with_capacity(rows.len());
    for (
        id,
        side,
        name,
        email,
        phone,
        tz,
        opted_out,
        informed,
        unreachable_at,
        unreachable_phone,
        suppressed_at,
        suppressed_address,
    ) in rows
    {
        let Some(side) = parse_side(&side) else {
            continue;
        };
        let whatsapp_unreachable = unreachable_at.is_some_and(|at| {
            now - at < chrono::Duration::days(WHATSAPP_UNREACHABLE_DAYS)
                && unreachable_phone.is_some()
                && unreachable_phone == phone
        });
        let email_suppressed = suppressed_at.is_some()
            && match (&suppressed_address, &email) {
                (Some(a), Some(e)) => a.eq_ignore_ascii_case(e),
                _ => false,
            };
        out.push(Contact {
            user: UserId(id),
            side,
            name,
            email,
            phone,
            tz,
            whatsapp_opted_out: opted_out.is_some(),
            whatsapp_informed: informed.is_some(),
            whatsapp_unreachable,
            email_suppressed,
            prefs: prefs.remove(&id).unwrap_or_default(),
        });
    }
    Ok(out)
}
