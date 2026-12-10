use crate::capability::CapSet;
use crate::ids::{ProjectId, RoleId, StudioId, UserId};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Studio,
    Client,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectScope {
    All,
    Assigned,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleGrant {
    pub role_id: RoleId,
    pub caps: CapSet,
    pub scope: ProjectScope,
}

#[derive(Debug, Clone)]
pub struct Principal {
    pub user_id: UserId,
    pub studio_id: StudioId,
    pub side: Side,
    pub studio_role: Option<RoleGrant>,
    pub memberships: HashMap<ProjectId, RoleGrant>,
    /// The real Admin behind a preview session, if any.
    pub preview_of: Option<UserId>,
    /// The sales grant (sales CRM): set only for a person whose one role is a sales role (no
    /// studio role; migration 0089). Only sales capabilities are ever read from it.
    pub sales_role: Option<RoleGrant>,
}
