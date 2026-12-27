//! The single authorisation decision point. Code checks capabilities here and
//! never role names.

use crate::capability::{Cap, Sides};
use crate::ids::ProjectId;
use crate::principal::{Principal, ProjectScope, Side};

pub fn can(p: &Principal, cap: Cap, project: Option<ProjectId>) -> bool {
    let meta = cap.meta();
    // A preview is read-only.
    if p.preview_of.is_some() && meta.mutating {
        return false;
    }
    // Sales capabilities (contract C1): studio-side people only, through the studio role or the
    // sales grant. The sales grant never counts for anything else.
    if cap.is_sales() {
        return p.side == Side::Studio
            && [&p.studio_role, &p.sales_role]
                .into_iter()
                .flatten()
                .any(|grant| grant.caps.contains(cap));
    }
    match p.side {
        Side::Studio => {
            let Some(role) = &p.studio_role else {
                return false;
            };
            if !role.caps.contains(cap) {
                return false;
            }
            match project {
                None => meta.studio_global,
                // On a project it reaches only by being on it, the membership's own rights
                // count: a guest's are a freelancer's, and only the project's lead shares
                // (`db::principal_loader::project_grant`).
                Some(id) => match role.scope {
                    ProjectScope::All => true,
                    ProjectScope::Assigned => p
                        .memberships
                        .get(&id)
                        .is_some_and(|grant| grant.caps.contains(cap)),
                },
            }
        }
        Side::Client => {
            // Client users never carry a studio role; studio-only caps are
            // refused even if they somehow appear in stored data.
            if p.studio_role.is_some() || meta.sides == Sides::StudioOnly {
                return false;
            }
            let Some(id) = project else {
                return false;
            };
            p.memberships
                .get(&id)
                .is_some_and(|grant| grant.caps.contains(cap))
        }
    }
}

/// Whether `p` may see studio people's names on studio-wide lists (the schedule, the studio
/// home): the capability held on any project the person reaches is enough. A role reaching every
/// project holds it for any id; an Assigned-scope role on one of its projects.
pub fn sees_artist_names(p: &Principal) -> bool {
    can(
        p,
        Cap::PeopleViewArtistNames,
        Some(ProjectId(uuid::Uuid::nil())),
    ) || p
        .memberships
        .keys()
        .any(|id| can(p, Cap::PeopleViewArtistNames, Some(*id)))
}

/// Whether a studio-side actor may hand out (assign, invite into, preview as, or edit a role to)
/// a studio grant with these capabilities and this reach: never more than the actor holds
/// themself. Only a studio actor with a studio role can grant anything; a grant reaching every
/// project needs an actor whose own role reaches every project.
pub fn grant_within(
    actor: &Principal,
    caps: impl IntoIterator<Item = Cap>,
    scope: Option<ProjectScope>,
) -> bool {
    if actor.side != Side::Studio {
        return false;
    }
    let Some(own) = &actor.studio_role else {
        return false;
    };
    if scope == Some(ProjectScope::All) && own.scope != ProjectScope::All {
        return false;
    }
    caps.into_iter().all(|cap| own.caps.contains(cap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Sides, client_offerable_caps, studio_offerable_caps};
    use crate::ids::{RoleId, StudioId, UserId};
    use crate::principal::{ProjectScope, RoleGrant, Side};
    use std::collections::HashMap;
    use strum::IntoEnumIterator;

    /// Rows in the catalogue table of the brief (Plan 8: + `history.export`; after a merge with
    /// Plans 6/7 this is the merged total).
    const CATALOGUE_ROWS: usize = 56; // 44 + Plan 7 notify.digest, alerts.receive + Plan 8 history.export + 8 sales + AI helper assistant.use

    fn grant(caps: impl IntoIterator<Item = Cap>, scope: ProjectScope) -> RoleGrant {
        RoleGrant {
            role_id: RoleId::new(),
            caps: caps.into_iter().collect(),
            scope,
        }
    }

    fn studio_principal(role: RoleGrant, memberships: HashMap<ProjectId, RoleGrant>) -> Principal {
        Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Studio,
            studio_role: Some(role),
            memberships,
            preview_of: None,
            sales_role: None,
        }
    }

    fn client_principal(memberships: HashMap<ProjectId, RoleGrant>) -> Principal {
        Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Client,
            studio_role: None,
            memberships,
            preview_of: None,
            sales_role: None,
        }
    }

    fn admin() -> Principal {
        studio_principal(
            grant(studio_offerable_caps(), ProjectScope::All),
            HashMap::new(),
        )
    }

    #[test]
    fn grant_within_needs_every_cap_and_the_reach() {
        let hr = studio_principal(
            grant([Cap::UsersManage, Cap::ProjectView], ProjectScope::Assigned),
            HashMap::new(),
        );
        assert!(grant_within(
            &hr,
            [Cap::ProjectView],
            Some(ProjectScope::Assigned)
        ));
        assert!(!grant_within(
            &hr,
            [Cap::RolesManage],
            Some(ProjectScope::Assigned)
        ));
        assert!(!grant_within(
            &hr,
            [Cap::ProjectView],
            Some(ProjectScope::All)
        ));
        let a = admin();
        assert!(grant_within(
            &a,
            studio_offerable_caps(),
            Some(ProjectScope::All)
        ));
        assert!(!grant_within(&client_principal(HashMap::new()), [], None));
    }

    #[test]
    fn admin_scope_all_can_view_any_project() {
        let p = admin();
        assert!(can(&p, Cap::ProjectView, Some(ProjectId::new())));
    }

    #[test]
    fn artist_sees_only_assigned_project() {
        let (a, b) = (ProjectId::new(), ProjectId::new());
        let membership = grant([Cap::ProjectView], ProjectScope::Assigned);
        let p = studio_principal(
            grant([Cap::ProjectView], ProjectScope::Assigned),
            HashMap::from([(a, membership)]),
        );
        assert!(can(&p, Cap::ProjectView, Some(a)));
        assert!(!can(&p, Cap::ProjectView, Some(b)));
    }

    /// D1, D2: on a project an Assigned-scope role reaches only by being on it, the membership's
    /// own rights decide (a guest's, or an artist who does not lead that project).
    #[test]
    fn a_narrowed_membership_decides_on_its_project() {
        let (a, b) = (ProjectId::new(), ProjectId::new());
        let role = grant(
            [Cap::ProjectView, Cap::VersionShare],
            ProjectScope::Assigned,
        );
        let p = studio_principal(
            role.clone(),
            HashMap::from([
                (a, role.clone()),
                (b, grant([Cap::ProjectView], ProjectScope::Assigned)),
            ]),
        );
        assert!(can(&p, Cap::VersionShare, Some(a)));
        assert!(can(&p, Cap::ProjectView, Some(b)));
        assert!(!can(&p, Cap::VersionShare, Some(b)));
    }

    #[test]
    fn client_needs_membership_for_each_project() {
        let (a, b) = (ProjectId::new(), ProjectId::new());
        let p = client_principal(HashMap::from([(
            a,
            grant([Cap::ProjectView], ProjectScope::Assigned),
        )]));
        assert!(can(&p, Cap::ProjectView, Some(a)));
        assert!(!can(&p, Cap::ProjectView, Some(b)));
        assert!(!can(&p, Cap::ProjectView, None));
    }

    #[test]
    fn client_never_gets_studio_only_cap_even_if_stored() {
        let a = ProjectId::new();
        let p = client_principal(HashMap::from([(
            a,
            grant(
                [Cap::ProjectView, Cap::VersionViewInternal],
                ProjectScope::Assigned,
            ),
        )]));
        assert!(can(&p, Cap::ProjectView, Some(a)));
        assert!(!can(&p, Cap::VersionViewInternal, Some(a)));
    }

    #[test]
    fn preview_denies_mutating() {
        let mut p = admin();
        p.preview_of = Some(UserId::new());
        assert!(can(&p, Cap::ProjectView, Some(ProjectId::new())));
        assert!(!can(&p, Cap::ProjectCreate, None));
    }

    #[test]
    fn studio_global_caps_need_no_project() {
        let lead = studio_principal(
            grant([Cap::ScheduleViewAll, Cap::ProjectEdit], ProjectScope::All),
            HashMap::new(),
        );
        assert!(can(&lead, Cap::ScheduleViewAll, None));
        assert!(!can(&lead, Cap::ProjectEdit, None));
    }

    /// AI helper: `assistant.use` is studio-wide (no project needed), studio-only, and read-only,
    /// so a client never holds it even if it appears in stored data.
    #[test]
    fn assistant_use_is_studio_wide() {
        let lead = studio_principal(
            grant([Cap::ProjectView, Cap::AssistantUse], ProjectScope::All),
            HashMap::new(),
        );
        assert!(can(&lead, Cap::AssistantUse, None));
        let artist = studio_principal(
            grant([Cap::AssistantUse], ProjectScope::Assigned),
            HashMap::new(),
        );
        assert!(can(&artist, Cap::AssistantUse, None));
        let without =
            studio_principal(grant([Cap::ProjectView], ProjectScope::All), HashMap::new());
        assert!(!can(&without, Cap::AssistantUse, None));
        let a = ProjectId::new();
        let client = client_principal(HashMap::from([(
            a,
            grant(
                [Cap::ProjectView, Cap::AssistantUse],
                ProjectScope::Assigned,
            ),
        )]));
        assert!(!can(&client, Cap::AssistantUse, None));
        assert!(!can(&client, Cap::AssistantUse, Some(a)));
        let meta = Cap::AssistantUse.meta();
        assert_eq!(Cap::AssistantUse.key(), "assistant.use");
        assert_eq!((meta.group, meta.label), ("Assistant", "Use the AI helper"));
        assert_eq!(meta.sides, Sides::StudioOnly);
        assert!(!meta.mutating && meta.studio_global);
        assert!(!client_offerable_caps().contains(&Cap::AssistantUse));
    }

    #[test]
    fn studio_without_the_cap_is_denied() {
        let p = studio_principal(grant([Cap::ProjectView], ProjectScope::All), HashMap::new());
        assert!(!can(&p, Cap::ProjectEdit, Some(ProjectId::new())));
    }

    #[test]
    fn client_offerable_excludes_locked() {
        let offered = client_offerable_caps();
        for locked in [
            Cap::VersionViewInternal,
            Cap::FilesViewInternal,
            Cap::MilestoneViewInternalWork,
            Cap::PeopleViewArtistNames,
            Cap::ScheduleViewAll,
            Cap::ProjectCreate,
            Cap::ClientDecisionRecord,
        ] {
            assert!(
                !offered.contains(&locked),
                "{} must not be offerable",
                locked.key()
            );
        }
        assert!(offered.contains(&Cap::ProjectView));
        assert!(offered.contains(&Cap::VersionApprove));
        assert!(
            studio_offerable_caps()
                .iter()
                .all(|c| c.meta().sides != Sides::ClientOnly)
        );
    }

    #[test]
    fn every_cap_key_round_trips() {
        for c in Cap::iter() {
            assert_eq!(Cap::from_key(c.key()), Some(c));
        }
        assert_eq!(Cap::from_key("nope"), None);
    }

    #[test]
    fn cap_keys_serialize_as_their_dotted_key() {
        for c in Cap::iter() {
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(json, format!("\"{}\"", c.key()));
            assert_eq!(serde_json::from_str::<Cap>(&json).unwrap(), c);
        }
    }

    fn sales_only(caps: impl IntoIterator<Item = Cap>) -> Principal {
        Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Studio,
            studio_role: None,
            memberships: HashMap::new(),
            preview_of: None,
            sales_role: Some(grant(caps, ProjectScope::All)),
        }
    }

    #[test]
    fn sales_cap_passes_through_either_grant() {
        // Studio role without it, sales role with it.
        let mut p = studio_principal(grant([Cap::ProjectView], ProjectScope::All), HashMap::new());
        p.sales_role = Some(grant([Cap::SalesUse], ProjectScope::All));
        assert!(can(&p, Cap::SalesUse, None));
        // Studio role with it, no sales role.
        let q = studio_principal(grant([Cap::SalesUse], ProjectScope::All), HashMap::new());
        assert!(can(&q, Cap::SalesUse, None));
        // Neither.
        let r = studio_principal(grant([Cap::ProjectView], ProjectScope::All), HashMap::new());
        assert!(!can(&r, Cap::SalesUse, None));
        // A sales-only user.
        assert!(can(&sales_only([Cap::SalesUse]), Cap::SalesUse, None));
        assert!(!can(&sales_only([Cap::SalesUse]), Cap::SalesSeeAll, None));
    }

    #[test]
    fn sales_cap_never_for_a_client() {
        let mut p = client_principal(HashMap::new());
        p.sales_role = Some(grant([Cap::SalesUse], ProjectScope::All));
        assert!(!can(&p, Cap::SalesUse, None));
        assert!(!can(&p, Cap::SalesUse, Some(ProjectId::new())));
    }

    #[test]
    fn preview_cannot_use_a_mutating_sales_cap() {
        let mut p = sales_only([Cap::SalesAssign, Cap::SalesNumbers]);
        p.preview_of = Some(UserId::new());
        assert!(!can(&p, Cap::SalesAssign, None));
        assert!(can(&p, Cap::SalesNumbers, None));
    }

    #[test]
    fn a_sales_role_grants_no_studio_cap() {
        let p = sales_only([Cap::SalesUse, Cap::SalesSeeAll]);
        assert!(!can(&p, Cap::ProjectCreate, None));
        assert!(!can(&p, Cap::ProjectView, Some(ProjectId::new())));
        // Even a studio key stored on the sales role does not count on the studio side.
        let q = sales_only([Cap::ProjectCreate, Cap::ScheduleViewAll]);
        assert!(!can(&q, Cap::ProjectCreate, None));
        assert!(!can(&q, Cap::ScheduleViewAll, None));
    }

    #[test]
    fn sales_caps_are_the_eight_keys() {
        let keys: Vec<&str> = Cap::iter().filter(|c| c.is_sales()).map(Cap::key).collect();
        assert_eq!(
            keys,
            [
                "sales.use",
                "sales.see_all",
                "sales.assign",
                "sales.import",
                "sales.settings",
                "sales.numbers",
                "sales.recordings_all",
                "sales.calling_admin"
            ]
        );
        assert!(!Cap::ProjectView.is_sales());
    }

    #[test]
    fn catalogue_has_exactly_the_brief_rows() {
        assert_eq!(Cap::iter().count(), CATALOGUE_ROWS);
        let keys: std::collections::BTreeSet<_> = Cap::iter().map(Cap::key).collect();
        assert_eq!(keys.len(), CATALOGUE_ROWS, "keys must be unique");
    }
}
