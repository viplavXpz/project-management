//! The one decision: which hints a connection may receive (D22, D25).
//!
//! A subscription is rebuilt from a freshly loaded principal every 60 s and at once on an
//! `access` hint for its person. The projects come from `domain::can` (`project.view`) over
//! the projects the person's database view shows, so the stream reaches exactly the projects
//! the REST endpoints would answer for.

use std::collections::HashSet;

use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::principal::{Principal, ProjectScope, Side};

use super::{Audience, Hint, Topic};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subscription {
    pub user: UserId,
    pub side: Side,
    /// Projects the person may view now.
    pub projects: HashSet<ProjectId>,
    /// `schedule.view_all`: project-less schedule hints.
    pub schedule: bool,
    /// The person's studio role reaches every project: a hint for a project not yet in
    /// `projects` may be a new project, so the stream re-authorises before deciding.
    pub reaches_all: bool,
    /// Sales CRM: `sales.see_all`, the `sales_all` audience.
    pub sales_all: bool,
}

/// The subscription of `p` over `candidates` (the projects of the person's studio that the
/// database shows them).
pub fn subscription(p: &Principal, candidates: &[ProjectId]) -> Subscription {
    let projects = candidates
        .iter()
        .copied()
        .filter(|id| can(p, Cap::ProjectView, Some(*id)))
        .collect();
    let reaches_all = p.side == Side::Studio
        && p.studio_role
            .as_ref()
            .is_some_and(|r| r.scope == ProjectScope::All && r.caps.contains(Cap::ProjectView));
    Subscription {
        user: p.user_id,
        side: p.side,
        projects,
        schedule: can(p, Cap::ScheduleViewAll, None),
        reaches_all,
        sales_all: can(p, Cap::SalesSeeAll, None),
    }
}

fn sees_project(s: &Subscription, h: &Hint) -> bool {
    h.project.is_some_and(|p| s.projects.contains(&p))
}

/// Whether this hint goes to this connection.
///
/// - `user`: only to that person;
/// - `studio`: studio side, project visible (a project-less hint: schedule hints for
///   `schedule.view_all` holders only);
/// - `client`: client side, project visible;
/// - `both`: project visible;
/// - `sales_all`: holders of `sales.see_all` (sales hints to one rep use `user`).
pub fn visible(s: &Subscription, h: &Hint) -> bool {
    match h.audience {
        Audience::User => h.user == Some(s.user),
        Audience::Studio => {
            s.side == Side::Studio
                && match h.project {
                    Some(_) => sees_project(s, h),
                    None => s.schedule && h.topic == Topic::Schedule,
                }
        }
        Audience::Client => s.side == Side::Client && sees_project(s, h),
        Audience::Both => sees_project(s, h),
        Audience::SalesAll => s.sales_all,
    }
}

/// A hint about a project this subscription does not know yet, which it might reach (a new
/// project for someone whose role reaches every project): re-authorise, then decide.
pub fn may_be_new_project(s: &Subscription, h: &Hint) -> bool {
    s.reaches_all
        && h.audience != Audience::User
        && h.audience != Audience::SalesAll
        && !(h.audience == Audience::Client && s.side != Side::Client)
        && h.project.is_some_and(|p| !s.projects.contains(&p))
}

/// An `access` hint for this person: re-authorise at once.
pub fn is_own_access(s: &Subscription, h: &Hint) -> bool {
    h.topic == Topic::Access && h.audience == Audience::User && h.user == Some(s.user)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use domain::capability::CapSet;
    use domain::ids::{RoleId, StudioId};
    use domain::principal::RoleGrant;
    use uuid::Uuid;

    use super::*;

    fn pid() -> ProjectId {
        ProjectId(Uuid::now_v7())
    }

    fn grant(caps: &[Cap], scope: ProjectScope) -> RoleGrant {
        RoleGrant {
            role_id: RoleId(Uuid::now_v7()),
            caps: caps.iter().copied().collect::<CapSet>(),
            scope,
        }
    }

    fn studio(scope: ProjectScope, caps: &[Cap], member_of: &[ProjectId]) -> Principal {
        Principal {
            user_id: UserId(Uuid::now_v7()),
            studio_id: StudioId(Uuid::now_v7()),
            side: Side::Studio,
            studio_role: Some(grant(caps, scope)),
            memberships: member_of
                .iter()
                .map(|p| (*p, grant(caps, ProjectScope::Assigned)))
                .collect(),
            preview_of: None,
            sales_role: None,
        }
    }

    fn client(member_of: &[ProjectId]) -> Principal {
        Principal {
            user_id: UserId(Uuid::now_v7()),
            studio_id: StudioId(Uuid::now_v7()),
            side: Side::Client,
            studio_role: None,
            memberships: member_of
                .iter()
                .map(|p| (*p, grant(&[Cap::ProjectView], ProjectScope::Assigned)))
                .collect::<HashMap<_, _>>(),
            preview_of: None,
            sales_role: None,
        }
    }

    fn sales(caps: &[Cap]) -> Principal {
        Principal {
            user_id: UserId(Uuid::now_v7()),
            studio_id: StudioId(Uuid::now_v7()),
            side: Side::Studio,
            studio_role: None,
            memberships: HashMap::new(),
            preview_of: None,
            sales_role: Some(grant(caps, ProjectScope::All)),
        }
    }

    #[test]
    fn sales_all_reaches_the_lead_and_not_a_rep() {
        let lead = subscription(&sales(&[Cap::SalesUse, Cap::SalesSeeAll]), &[]);
        let rep = subscription(&sales(&[Cap::SalesUse]), &[]);
        let artist = subscription(
            &studio(ProjectScope::Assigned, &[Cap::ProjectView], &[]),
            &[],
        );
        let h = hint(None, Audience::SalesAll, Topic::SalesInbox);
        assert!(visible(&lead, &h));
        assert!(!visible(&rep, &h));
        assert!(!visible(&artist, &h));
    }

    #[test]
    fn a_sales_user_hint_reaches_only_that_user() {
        let rep = sales(&[Cap::SalesUse]);
        let other = sales(&[Cap::SalesUse, Cap::SalesSeeAll]);
        let mut h = hint(None, Audience::User, Topic::SalesToday);
        h.user = Some(rep.user_id);
        assert!(visible(&subscription(&rep, &[]), &h));
        assert!(!visible(&subscription(&other, &[]), &h));
    }

    #[test]
    fn studio_hints_do_not_reach_a_sales_only_user() {
        let rep = subscription(&sales(&[Cap::SalesUse, Cap::SalesSeeAll]), &[]);
        let a = pid();
        for h in [
            hint(Some(a), Audience::Studio, Topic::Comments),
            hint(Some(a), Audience::Both, Topic::Project),
            hint(None, Audience::Studio, Topic::Schedule),
            hint(None, Audience::Studio, Topic::Planning),
        ] {
            assert!(!visible(&rep, &h), "{h:?}");
            assert!(!may_be_new_project(&rep, &h), "{h:?}");
        }
    }

    fn hint(project: Option<ProjectId>, audience: Audience, topic: Topic) -> Hint {
        Hint {
            txid: 1,
            project,
            audience,
            user: None,
            topic,
            subject: None,
        }
    }

    #[test]
    fn audiences_by_side_and_project() {
        let (a, b) = (pid(), pid());
        let lead = studio(
            ProjectScope::All,
            &[Cap::ProjectView, Cap::ScheduleViewAll],
            &[],
        );
        let artist = studio(ProjectScope::Assigned, &[Cap::ProjectView], &[a]);
        let cl = client(&[a]);
        let s_lead = subscription(&lead, &[a, b]);
        let s_artist = subscription(&artist, &[a, b]);
        let s_client = subscription(&cl, &[a, b]);
        assert_eq!(s_lead.projects.len(), 2);
        assert!(s_lead.reaches_all && s_lead.schedule);
        assert_eq!(s_artist.projects, HashSet::from([a]));
        assert!(!s_artist.reaches_all && !s_artist.schedule);
        assert_eq!(s_client.projects, HashSet::from([a]));

        let studio_a = hint(Some(a), Audience::Studio, Topic::Comments);
        assert!(visible(&s_lead, &studio_a) && visible(&s_artist, &studio_a));
        assert!(
            !visible(&s_client, &studio_a),
            "a client never gets a studio hint"
        );

        let client_a = hint(Some(a), Audience::Client, Topic::Comments);
        assert!(visible(&s_client, &client_a));
        assert!(!visible(&s_lead, &client_a) && !visible(&s_artist, &client_a));

        let both_a = hint(Some(a), Audience::Both, Topic::Versions);
        assert!(
            visible(&s_lead, &both_a) && visible(&s_artist, &both_a) && visible(&s_client, &both_a)
        );
        let both_b = hint(Some(b), Audience::Both, Topic::Versions);
        assert!(visible(&s_lead, &both_b));
        assert!(!visible(&s_artist, &both_b) && !visible(&s_client, &both_b));

        let schedule = hint(None, Audience::Studio, Topic::Schedule);
        assert!(visible(&s_lead, &schedule) && !visible(&s_artist, &schedule));
        let other = hint(None, Audience::Studio, Topic::Planning);
        assert!(!visible(&s_lead, &other));
        assert!(!visible(
            &s_client,
            &hint(None, Audience::Both, Topic::Project)
        ));
    }

    #[test]
    fn user_hints_reach_only_their_person() {
        let p = client(&[]);
        let s = subscription(&p, &[]);
        let mut h = hint(None, Audience::User, Topic::Notices);
        h.user = Some(p.user_id);
        assert!(visible(&s, &h));
        h.user = Some(UserId(Uuid::now_v7()));
        assert!(!visible(&s, &h));
        h.topic = Topic::Access;
        assert!(!is_own_access(&s, &h));
        h.user = Some(p.user_id);
        assert!(is_own_access(&s, &h));
    }

    #[test]
    fn unknown_projects_trigger_a_recheck_only_for_reach_all() {
        let (a, new) = (pid(), pid());
        let lead = subscription(&studio(ProjectScope::All, &[Cap::ProjectView], &[]), &[a]);
        let artist = subscription(
            &studio(ProjectScope::Assigned, &[Cap::ProjectView], &[a]),
            &[a],
        );
        let h = hint(Some(new), Audience::Both, Topic::Project);
        assert!(may_be_new_project(&lead, &h));
        assert!(!may_be_new_project(&artist, &h));
        assert!(!may_be_new_project(
            &lead,
            &hint(Some(a), Audience::Both, Topic::Project)
        ));
        assert!(!may_be_new_project(
            &lead,
            &hint(Some(new), Audience::Client, Topic::Comments)
        ));
    }
}
