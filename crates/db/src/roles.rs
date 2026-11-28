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
            BuiltinCaps::AllStudioExcept(excluded) => studio_offerable_caps()
                .into_iter()
                .filter(|c| !excluded.contains(c))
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

const ARTIST_CAPS: &[Cap] = &[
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
    Cap::PeopleViewArtistNames,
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
        name: "Lead",
        side: Side::Studio,
        scope: Some(ProjectScope::All),
        caps: BuiltinCaps::AllStudioExcept(&[
            Cap::UsersManage,
            Cap::RolesManage,
            Cap::SettingsManage,
            Cap::AuditView,
            Cap::PreviewAsUse,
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
        caps: BuiltinCaps::Exactly(ARTIST_CAPS),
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

/// Ids of a studio's built-in roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinRoles {
    pub admin: RoleId,
    pub lead: RoleId,
    pub artist: RoleId,
    pub freelancer: RoleId,
    pub client_lead: RoleId,
    pub client_reviewer: RoleId,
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
    tx.commit().await?;
    Ok(BuiltinRoles {
        admin: ids[0],
        lead: ids[1],
        artist: ids[2],
        freelancer: ids[3],
        client_lead: ids[4],
        client_reviewer: ids[5],
    })
}
