//! Built-in roles.
//!
//! [`seed_builtin_roles`] writes `is_builtin` / `builtin_key`, which `xp_app` has no grant for:
//! it must run on an owner (`xp_migrator`) connection — the bootstrap binary, or `TestDb.admin`
//! in tests (ruling R16(e)).

use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{RoleId, StudioId};
use domain::principal::{ProjectScope, Side};
use sqlx::PgConnection;
use uuid::Uuid;

/// Definition of one built-in role.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinRole {
    /// `roles.builtin_key`.
    pub key: &'static str,
    pub name: &'static str,
    pub side: Side,
    /// `Some` for studio roles, `None` for client roles.
    pub scope: Option<ProjectScope>,
    caps: BuiltinCaps,
}

#[derive(Debug, Clone, Copy)]
enum BuiltinCaps {
    /// Every studio-offerable capability (StudioOnly + Both).
    AllStudio,
    /// Every studio-offerable capability except these.
    AllStudioExcept(&'static [Cap]),
    Exactly(&'static [Cap]),
}

impl BuiltinRole {
    /// The capabilities a freshly seeded role holds.
    pub fn caps(&self) -> Vec<Cap> {
        match self.caps {
            BuiltinCaps::AllStudio => studio_offerable_caps(),
            // Sales capabilities come with a sales grant (or Admin's fixed set), never with a
            // studio built-in such as Lead.
            BuiltinCaps::AllStudioExcept(excluded) => studio_offerable_caps()
                .into_iter()
                .filter(|c| !excluded.contains(c) && !c.is_sales())
                .collect(),
            BuiltinCaps::Exactly(caps) => caps.to_vec(),
        }
    }

    /// Whether the capability set is fixed (re-seeding restores it). Only Admin's is
    /// (ruling R17); the others stay editable and re-seeding never touches them.
    pub fn caps_fixed(&self) -> bool {
        matches!(self.caps, BuiltinCaps::AllStudio)
    }
}

/// The built-in Artist role. Since 9 Dec 2026 (owner decision; migration 0085) an artist runs
/// their own projects end to end: they create one, plan it, deal with the client, share and deliver,
/// on the projects they are on (the role's scope stays Assigned). Freelancers keep the old list
/// (`FREELANCER_CAPS`), whatever role they are given.
const ARTIST_CAPS: &[Cap] = &[
    Cap::ProjectView,
    Cap::ProjectCreate,
    Cap::ProjectEdit,
    Cap::ProjectArchive,
    Cap::MilestoneEdit,
    Cap::TaskEdit,
    Cap::TaskAssign,
    Cap::PlanSend,
    Cap::DateChangeRequest,
    Cap::ClientDecisionRecord,
    Cap::DelayFlagView,
    Cap::StudioNotePost,
    Cap::ScheduleViewAll,
    Cap::VersionShare,
    Cap::CommentAssign,
    Cap::CommentResolveAny,
    Cap::RoundMarkNotCounted,
    Cap::ExtraRoundDecide,
    Cap::WatermarkManage,
    Cap::PeopleViewClientContacts,
    Cap::ClientInvite,
    Cap::HistoryExport,
    Cap::MilestoneViewInternalWork,
    Cap::VersionViewInternal,
    Cap::VersionViewShared,
    Cap::VersionUpload,
    Cap::CommentCreate,
    Cap::CommentResolveOwn,
    Cap::FilesViewInternal,
    Cap::BriefUpload,
    Cap::FinalDownload,
    Cap::FinalUpload,
    Cap::PeopleViewArtistNames,
    // Plan 5 D16: artists set the status of their own work from My work.
    Cap::WorkStatusOwn,
    // AI helper (design 5.5). Not in the Freelancer role's list; the helper also refuses anyone
    // marked as a freelancer whatever their role.
    Cap::AssistantUse,
];

/// The built-in Freelancer role: what an artist could do before 9 Dec 2026 (upload, comment, their
/// own work), less the AI helper (controller ruling), because of the data the helper sends out.
/// Anyone marked as a freelancer may hold only a role within this list ([`within_freelancer_limit`]).
pub const FREELANCER_CAPS: &[Cap] = &[
    Cap::ProjectView,
    Cap::MilestoneViewInternalWork,
    Cap::VersionViewInternal,
    Cap::VersionViewShared,
    Cap::VersionUpload,
    Cap::CommentCreate,
    Cap::CommentResolveOwn,
    Cap::FilesViewInternal,
    Cap::BriefUpload,
    Cap::FinalDownload,
    Cap::FinalUpload,
    Cap::PeopleViewArtistNames,
    Cap::WorkStatusOwn,
];

/// What someone on a project only as a guest (to QC one draft, or for a comment passed on to
/// them) may use there (owner, D2): the freelancer's list without brief files, which the API
/// refuses any caller held to a freelancer's limits (`routes::versions::not_freelancer_brief`;
/// audit 23 Dec, round 6, 6.6), so `/api/me` never offers them. `app.guest_caps()` (migration
/// 0142) is the same list; a test keeps the two the same.
pub const GUEST_CAPS: &[Cap] = &[
    Cap::ProjectView,
    Cap::MilestoneViewInternalWork,
    Cap::VersionViewInternal,
    Cap::VersionViewShared,
    Cap::VersionUpload,
    Cap::CommentCreate,
    Cap::CommentResolveOwn,
    Cap::FilesViewInternal,
    Cap::FinalDownload,
    Cap::FinalUpload,
    Cap::PeopleViewArtistNames,
    Cap::WorkStatusOwn,
];

/// The Lead's powers on a project (owner, D1 and B16, 26 Dec 2026; B19, 27 Dec): a role that
/// reaches a project only because the person is on it holds these there only where they created
/// it or are its contact ([`crate::principal_loader::project_grant`]). Client-facing or hard to
/// undo: sharing, the project's settings, archiving, sending the plan, recording the client's
/// decisions, inviting or removing client people, extra rounds, marking a round not counted;
/// and (B19) moving the client's agreed dates or asking the client for a date change, the
/// client-visible studio note, and the watermark. An artist on a colleague's project keeps
/// drafts, comments and tasks, and may still keep the dates when the studio absorbs a delay
/// (`milestone.edit`). `app.lead_caps()` (migration 0142) is the same list; a test keeps the two
/// the same.
pub const LEAD_CAPS: &[Cap] = &[
    Cap::VersionShare,
    Cap::ProjectEdit,
    Cap::ProjectArchive,
    Cap::PlanSend,
    Cap::ClientDecisionRecord,
    Cap::ClientInvite,
    Cap::ExtraRoundDecide,
    Cap::RoundMarkNotCounted,
    Cap::DateChangeRequest,
    Cap::StudioNotePost,
    Cap::WatermarkManage,
];

/// The six built-in roles, in seeding order.
pub const BUILTIN_ROLES: [BuiltinRole; 6] = [
    BuiltinRole {
        key: "admin",
        name: "Admin",
        side: Side::Studio,
        scope: Some(ProjectScope::All),
        caps: BuiltinCaps::AllStudio,
    },
    BuiltinRole {
        key: "lead",
        name: "Lead Artist",
        side: Side::Studio,
        scope: Some(ProjectScope::All),
        caps: BuiltinCaps::AllStudioExcept(&[
            Cap::UsersManage,
            Cap::RolesManage,
            Cap::SettingsManage,
            Cap::AuditView,
            Cap::PreviewAsUse,
            // Plan 7 (D28): system alerts go to Admins only.
            Cap::AlertsReceive,
        ]),
    },
    BuiltinRole {
        key: "artist",
        name: "Artist",
        side: Side::Studio,
        scope: Some(ProjectScope::Assigned),
        caps: BuiltinCaps::Exactly(ARTIST_CAPS),
    },
    BuiltinRole {
        key: "freelancer",
        name: "Freelancer",
        side: Side::Studio,
        scope: Some(ProjectScope::Assigned),
        caps: BuiltinCaps::Exactly(FREELANCER_CAPS),
    },
    BuiltinRole {
        key: "client_lead",
        name: "Client lead",
        side: Side::Client,
        scope: None,
        caps: BuiltinCaps::Exactly(&[
            Cap::ProjectView,
            Cap::VersionViewShared,
            Cap::CommentCreate,
            Cap::FeedbackSend,
            Cap::VersionApprove,
            Cap::PlanConfirm,
            Cap::DateChangeDecide,
            Cap::ExtraRoundRequest,
            Cap::ClientInvite,
            Cap::BriefUpload,
            Cap::FinalDownload,
        ]),
    },
    BuiltinRole {
        key: "client_reviewer",
        name: "Client reviewer",
        side: Side::Client,
        scope: None,
        caps: BuiltinCaps::Exactly(&[
            Cap::ProjectView,
            Cap::VersionViewShared,
            Cap::CommentCreate,
            Cap::BriefUpload,
            Cap::FinalDownload,
        ]),
    },
];

/// The two built-in sales roles (sales CRM, contract C1): area `sales`, side studio, scope all.
/// They are held through `app.sales_grants`, never a studio membership. Their capability sets
/// stay editable like the other non-Admin built-ins.
pub const SALES_BUILTIN_ROLES: [(&str, &str, &[Cap]); 2] = [
    ("sales_rep", "Sales rep", &[Cap::SalesUse]),
    (
        "sales_lead",
        "Sales manager",
        &[
            Cap::SalesUse,
            Cap::SalesSeeAll,
            Cap::SalesAssign,
            Cap::SalesImport,
            Cap::SalesSettings,
            Cap::SalesNumbers,
            Cap::SalesRecordingsAll,
            Cap::SalesCallingAdmin,
        ],
    ),
];

/// Ids of a studio's built-in roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinRoles {
    pub admin: RoleId,
    pub lead: RoleId,
    pub artist: RoleId,
    pub freelancer: RoleId,
    pub client_lead: RoleId,
    pub client_reviewer: RoleId,
    pub sales_rep: RoleId,
    pub sales_lead: RoleId,
}

fn side_str(side: Side) -> &'static str {
    match side {
        Side::Studio => "studio",
        Side::Client => "client",
    }
}

fn scope_str(scope: ProjectScope) -> &'static str {
    match scope {
        ProjectScope::All => "all",
        ProjectScope::Assigned => "assigned",
    }
}

/// Create the studio's built-in roles with their default capabilities. Idempotent:
/// an existing built-in (matched by `builtin_key`) is left as it is, except that the Admin role
/// is topped up to every studio-offerable capability (its set is fixed). Edits to the other
/// built-ins' names and capabilities survive re-seeding.
///
/// Must run on an owner (`xp_migrator`) connection; runs in its own transaction.
pub async fn seed_builtin_roles(
    conn: &mut PgConnection,
    studio_id: StudioId,
) -> Result<BuiltinRoles, sqlx::Error> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let mut ids = Vec::with_capacity(BUILTIN_ROLES.len());
    for role in BUILTIN_ROLES {
        let created: Option<Uuid> = sqlx::query_scalar(
            "insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key) \
             values ($1, $2, $3, $4, true, $5) \
             on conflict (studio_id, builtin_key) do nothing \
             returning id",
        )
        .bind(studio_id.as_uuid())
        .bind(side_str(role.side))
        .bind(role.name)
        .bind(role.scope.map(scope_str))
        .bind(role.key)
        .fetch_optional(&mut *tx)
        .await?;
        let id = match created {
            Some(id) => id,
            None => {
                sqlx::query_scalar(
                    "select id from app.roles where studio_id = $1 and builtin_key = $2",
                )
                .bind(studio_id.as_uuid())
                .bind(role.key)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        if created.is_some() || role.caps_fixed() {
            let keys: Vec<&str> = role.caps().into_iter().map(Cap::key).collect();
            sqlx::query(
                "insert into app.role_capabilities (role_id, studio_id, cap_key) \
                 select $1, $2, k from unnest($3::text[]) as k \
                 on conflict (role_id, cap_key) do nothing",
            )
            .bind(id)
            .bind(studio_id.as_uuid())
            .bind(&keys)
            .execute(&mut *tx)
            .await?;
        }
        if role.caps_fixed() {
            // Drop anything outside the fixed set (e.g. a capability removed from the catalogue).
            let keys: Vec<&str> = role.caps().into_iter().map(Cap::key).collect();
            sqlx::query(
                "delete from app.role_capabilities where role_id = $1 and cap_key <> all($2::text[])",
            )
            .bind(id)
            .bind(&keys)
            .execute(&mut *tx)
            .await?;
        }
        ids.push(RoleId(id));
    }
    // Migration tests seed a database stopped before 0051 (no sales area yet): skip the sales
    // built-ins there; their ids read as nil.
    let sales_area: bool = sqlx::query_scalar(
        "select exists (select 1 from information_schema.columns          where table_schema = 'app' and table_name = 'roles' and column_name = 'area')",
    )
    .fetch_one(&mut *tx)
    .await?;
    for (key, name, caps) in SALES_BUILTIN_ROLES.into_iter().filter(|_| sales_area) {
        let created: Option<Uuid> = sqlx::query_scalar(
            "insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key, area)              values ($1, 'studio', $2, 'all', true, $3, 'sales')              on conflict (studio_id, builtin_key) do nothing              returning id",
        )
        .bind(studio_id.as_uuid())
        .bind(name)
        .bind(key)
        .fetch_optional(&mut *tx)
        .await?;
        let id = match created {
            Some(id) => {
                let keys: Vec<&str> = caps.iter().map(|c| c.key()).collect();
                sqlx::query(
                    "insert into app.role_capabilities (role_id, studio_id, cap_key)                      select $1, $2, k from unnest($3::text[]) as k                      on conflict (role_id, cap_key) do nothing",
                )
                .bind(id)
                .bind(studio_id.as_uuid())
                .bind(&keys)
                .execute(&mut *tx)
                .await?;
                id
            }
            None => {
                sqlx::query_scalar(
                    "select id from app.roles where studio_id = $1 and builtin_key = $2",
                )
                .bind(studio_id.as_uuid())
                .bind(key)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        ids.push(RoleId(id));
    }
    if sales_area {
        // The sales statuses of a new studio (sales CRM contract C2), idempotent.
        sqlx::query("select app.sales_seed_studio($1)")
            .bind(studio_id.as_uuid())
            .execute(&mut *tx)
            .await?;
    } else {
        ids.extend([RoleId(Uuid::nil()), RoleId(Uuid::nil())]);
    }
    tx.commit().await?;
    Ok(BuiltinRoles {
        admin: ids[0],
        lead: ids[1],
        artist: ids[2],
        freelancer: ids[3],
        client_lead: ids[4],
        client_reviewer: ids[5],
        sales_rep: ids[6],
        sales_lead: ids[7],
    })
}

// ---------------------------------------------------------------------------------------------
// Administration (Task 9). Every function runs on a connection inside `db::tx::with_user` for
// the acting Admin, so forced RLS scopes it to their studio; the capability checks and the
// guardrails (which map to API error codes) are the caller's.
// ---------------------------------------------------------------------------------------------

/// Where a role is held: a studio membership, or a sales grant (contract C1). A person holds one
/// role, of either area (migration 0089).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleArea {
    Studio,
    Sales,
}

impl RoleArea {
    pub fn as_str(self) -> &'static str {
        match self {
            RoleArea::Studio => "studio",
            RoleArea::Sales => "sales",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "studio" => Some(RoleArea::Studio),
            "sales" => Some(RoleArea::Sales),
            _ => None,
        }
    }
}

/// One role with its capabilities and how much it is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRecord {
    pub id: RoleId,
    pub side: Side,
    /// `Sales` for the sales roles (held through `app.sales_grants`).
    pub area: RoleArea,
    pub name: String,
    /// `Some` for studio roles, `None` for client roles.
    pub scope: Option<ProjectScope>,
    pub is_builtin: bool,
    /// `admin`, `lead`, ... for built-ins.
    pub builtin_key: Option<String>,
    /// Sorted dotted capability keys.
    pub caps: Vec<String>,
    /// Users holding the role: studio memberships plus non-removed project members.
    pub member_count: i64,
    /// Any row at all that references the role (memberships, project members of any status,
    /// invitations in any state): a role with references cannot be deleted.
    pub references: i64,
}

const ROLE_SELECT: &str = "select r.id, r.side, r.name, r.project_scope, r.is_builtin, r.builtin_key, \
     coalesce((select array_agg(c.cap_key order by c.cap_key) \
               from app.role_capabilities c where c.role_id = r.id), '{}'::text[]) as caps, \
     (select count(distinct u.id) from app.users u \
       where u.status <> 'deactivated' \
         and (exists (select 1 from app.studio_memberships m \
                      where m.role_id = r.id and m.user_id = u.id) \
              or exists (select 1 from app.sales_grants g \
                         where g.role_id = r.id and g.user_id = u.id) \
              or exists (select 1 from app.project_members pm \
                         where pm.role_id = r.id and pm.user_id = u.id \
                           and pm.status <> 'removed'))) as member_count, \
     (select count(*) from app.studio_memberships m where m.role_id = r.id) \
       + (select count(*) from app.sales_grants g where g.role_id = r.id) \
       + (select count(*) from app.project_members pm where pm.role_id = r.id) \
       + (select count(*) from app.invitations i where i.role_id = r.id) as refs, \
     r.area \
     from app.roles r where r.studio_id = app.current_studio_id()";

type RoleRow = (
    Uuid,
    String,
    String,
    Option<String>,
    bool,
    Option<String>,
    Vec<String>,
    i64,
    i64,
    String,
);

fn role_from_row(row: RoleRow) -> Result<RoleRecord, sqlx::Error> {
    let (id, side, name, scope, is_builtin, builtin_key, caps, member_count, references, area) =
        row;
    let side = crate::users::parse_side(&side)
        .ok_or_else(|| sqlx::Error::Protocol("unknown role side".into()))?;
    let area =
        RoleArea::parse(&area).ok_or_else(|| sqlx::Error::Protocol("unknown role area".into()))?;
    let scope = match scope.as_deref() {
        None => None,
        Some("all") => Some(ProjectScope::All),
        Some("assigned") => Some(ProjectScope::Assigned),
        Some(_) => return Err(sqlx::Error::Protocol("unknown role scope".into())),
    };
    Ok(RoleRecord {
        id: RoleId(id),
        side,
        area,
        name,
        scope,
        is_builtin,
        builtin_key,
        caps,
        member_count,
        references,
    })
}

/// Every role of the studio: per side, the studio roles (built-ins first, then custom roles by
/// creation), then the sales roles.
pub async fn list_roles(conn: &mut PgConnection) -> Result<Vec<RoleRecord>, sqlx::Error> {
    let sql = format!(
        "{ROLE_SELECT} order by r.side, r.area = 'sales', not r.is_builtin, \
         array_position(array['sales_rep', 'sales_lead'], r.builtin_key), r.created_at, r.id"
    );
    let rows: Vec<RoleRow> = sqlx::query_as(&sql).fetch_all(conn).await?;
    rows.into_iter().map(role_from_row).collect()
}

/// One role of the studio, of either area (`None` when unknown or in another studio).
pub async fn get_role(
    conn: &mut PgConnection,
    id: RoleId,
) -> Result<Option<RoleRecord>, sqlx::Error> {
    let sql = format!("{ROLE_SELECT} and r.id = $1");
    let row: Option<RoleRow> = sqlx::query_as(&sql)
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await?;
    row.map(role_from_row).transpose()
}

/// The name of one role of the studio (`None` when unknown, in another studio, or not readable
/// in the context: a client reads client roles only).
pub async fn name_of(conn: &mut PgConnection, id: RoleId) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("select name from app.roles where id = $1")
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await
}

/// Serialise every change that can alter who the active Admins are, per studio: a transaction-
/// scoped advisory lock, released at commit or rollback. Take it BEFORE reading anything the
/// last-admin guard depends on, so a second concurrent change re-reads the committed result of
/// the first (read committed gives each statement a fresh snapshot).
pub async fn lock_admin_set(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(\
         hashtextextended('xp:admin_set:' || app.current_studio_id()::text, 0))",
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Active studio users, not freelancers, whose role holds BOTH `users.manage` and
/// `roles.manage`. Invited and deactivated users do not count. Freelancers do not count
/// either: their access is time-limited and they sign in without Google. `excluding` leaves
/// one user out (used to predict the effect of deactivating them).
pub async fn count_effective_admins(
    conn: &mut PgConnection,
    excluding: Option<domain::ids::UserId>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.users u \
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         where u.studio_id = app.current_studio_id() and u.status = 'active' \
           and ($1::uuid is null or u.id <> $1) \
           and not m.is_freelancer \
           and exists (select 1 from app.role_capabilities c \
                       where c.role_id = m.role_id and c.cap_key = 'users.manage') \
           and exists (select 1 from app.role_capabilities c \
                       where c.role_id = m.role_id and c.cap_key = 'roles.manage')",
    )
    .bind(excluding.map(|u| u.as_uuid()))
    .fetch_one(conn)
    .await
}

/// Whether a role of `side` already uses `name` (case-insensitive), ignoring `except`.
pub async fn name_taken(
    conn: &mut PgConnection,
    side: Side,
    name: &str,
    except: Option<RoleId>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.roles r \
         where r.studio_id = app.current_studio_id() and r.side = $1 \
           and lower(r.name) = lower($2) and ($3::uuid is null or r.id <> $3))",
    )
    .bind(side_str(side))
    .bind(name)
    .bind(except.map(|r| r.as_uuid()))
    .fetch_one(conn)
    .await
}

/// Insert a custom role with `caps` (already validated). Returns its id.
pub async fn create_role(
    conn: &mut PgConnection,
    side: Side,
    name: &str,
    scope: Option<ProjectScope>,
    caps: &[&str],
) -> Result<RoleId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.roles (studio_id, side, name, project_scope) \
         values (app.current_studio_id(), $1, $2, $3) returning id",
    )
    .bind(side_str(side))
    .bind(name)
    .bind(scope.map(scope_str))
    .fetch_one(&mut *conn)
    .await?;
    replace_caps(conn, RoleId(id), caps).await?;
    Ok(RoleId(id))
}

/// Change a role's name and/or project scope.
pub async fn update_role(
    conn: &mut PgConnection,
    id: RoleId,
    name: Option<&str>,
    scope: Option<ProjectScope>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.roles set name = coalesce($2, name), \
         project_scope = coalesce($3, project_scope) where id = $1",
    )
    .bind(id.as_uuid())
    .bind(name)
    .bind(scope.map(scope_str))
    .execute(conn)
    .await?;
    Ok(())
}

/// Make `caps` exactly the role's capability set (removed ones deleted, new ones added).
pub async fn replace_caps(
    conn: &mut PgConnection,
    id: RoleId,
    caps: &[&str],
) -> Result<(), sqlx::Error> {
    // Insert before deleting: someone editing their own role may be removing `roles.manage`, and
    // the database refuses the insert once they no longer hold it (FX1, DATA-2).
    sqlx::query(
        "insert into app.role_capabilities (role_id, studio_id, cap_key) \
         select $1, app.current_studio_id(), k from unnest($2::text[]) as k \
         on conflict (role_id, cap_key) do nothing",
    )
    .bind(id.as_uuid())
    .bind(caps)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "delete from app.role_capabilities where role_id = $1 and cap_key <> all($2::text[])",
    )
    .bind(id.as_uuid())
    .bind(caps)
    .execute(conn)
    .await?;
    Ok(())
}

/// Delete a role (its capabilities cascade). `xp_app` cannot delete built-ins (policy).
pub async fn delete_role(conn: &mut PgConnection, id: RoleId) -> Result<bool, sqlx::Error> {
    let res = sqlx::query("delete from app.roles where id = $1")
        .bind(id.as_uuid())
        .execute(conn)
        .await?;
    Ok(res.rows_affected() > 0)
}

/// Whether any freelancer holds the studio role.
pub async fn freelancer_holds(conn: &mut PgConnection, id: RoleId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.studio_memberships m \
         where m.role_id = $1 and m.is_freelancer)",
    )
    .bind(id.as_uuid())
    .fetch_one(conn)
    .await
}

/// Whether a role with `caps` may be held by someone marked as a freelancer: nothing beyond the
/// built-in Freelancer role's list (owner decision, 9 Dec 2026: freelancers do not run projects).
pub fn within_freelancer_limit(caps: &[Cap]) -> bool {
    caps.iter().all(|c| FREELANCER_CAPS.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freelancer_is_within_artist_less_the_helper() {
        assert!(FREELANCER_CAPS.iter().all(|c| ARTIST_CAPS.contains(c)));
        assert!(!FREELANCER_CAPS.contains(&Cap::AssistantUse));
    }

    #[test]
    fn artists_run_projects_and_freelancers_do_not() {
        for cap in [
            Cap::ProjectCreate,
            Cap::PlanSend,
            Cap::VersionShare,
            Cap::ClientInvite,
            Cap::ScheduleViewAll,
        ] {
            assert!(ARTIST_CAPS.contains(&cap), "{cap:?}");
            assert!(!FREELANCER_CAPS.contains(&cap), "{cap:?}");
        }
        // Never studio administration or schedule edits.
        for cap in [
            Cap::UsersManage,
            Cap::RolesManage,
            Cap::SettingsManage,
            Cap::ScheduleEdit,
            Cap::AuditView,
        ] {
            assert!(!ARTIST_CAPS.contains(&cap), "{cap:?}");
        }
        assert!(within_freelancer_limit(FREELANCER_CAPS));
        assert!(!within_freelancer_limit(ARTIST_CAPS));
    }

    /// Round 6 (6.6): a guest holds the freelancer's list less brief files, which the API refuses
    /// anyone held to a freelancer's limits.
    #[test]
    fn a_guest_holds_the_freelancers_list_less_brief_files() {
        let mut want: Vec<Cap> = FREELANCER_CAPS
            .iter()
            .copied()
            .filter(|c| *c != Cap::BriefUpload)
            .collect();
        want.sort();
        let mut guest = GUEST_CAPS.to_vec();
        guest.sort();
        assert_eq!(guest, want);
    }

    /// B19 (owner, 27 Dec 2026): the agreed dates, the client-visible note and the watermark are
    /// the Lead's; keeping the dates (`milestone.edit`) and the day-to-day work are not. Every
    /// Lead power is one the built-in Artist holds on the projects they run.
    #[test]
    fn the_leads_powers_include_b19_and_leave_the_teams_work() {
        for cap in [
            Cap::DateChangeRequest,
            Cap::StudioNotePost,
            Cap::WatermarkManage,
        ] {
            assert!(LEAD_CAPS.contains(&cap), "{cap:?}");
        }
        for cap in [
            Cap::MilestoneEdit,
            Cap::TaskEdit,
            Cap::TaskAssign,
            Cap::VersionUpload,
            Cap::CommentCreate,
            Cap::CommentAssign,
        ] {
            assert!(!LEAD_CAPS.contains(&cap), "{cap:?}");
        }
        assert!(LEAD_CAPS.iter().all(|c| ARTIST_CAPS.contains(c)));
        assert!(LEAD_CAPS.iter().all(|c| !GUEST_CAPS.contains(c)));
    }
}
