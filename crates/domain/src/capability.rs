//! The capability catalogue. Keys are persisted and returned by the API: they
//! must never change.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use strum::{EnumIter, IntoEnumIterator};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sides {
    StudioOnly,
    ClientOnly,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapMeta {
    pub group: &'static str,
    pub label: &'static str,
    pub sides: Sides,
    pub mutating: bool,
    pub studio_global: bool,
}

macro_rules! catalogue {
    ($($variant:ident, $key:literal, $group:literal, $label:literal, $sides:ident, $mutating:literal, $global:literal;)+) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, EnumIter,
        )]
        pub enum Cap {
            $(#[serde(rename = $key)] $variant,)+
        }

        impl Cap {
            pub fn key(self) -> &'static str {
                match self { $(Cap::$variant => $key,)+ }
            }

            pub fn from_key(key: &str) -> Option<Cap> {
                match key { $($key => Some(Cap::$variant),)+ _ => None }
            }

            pub fn meta(self) -> CapMeta {
                match self {
                    $(Cap::$variant => CapMeta {
                        group: $group,
                        label: $label,
                        sides: Sides::$sides,
                        mutating: $mutating,
                        studio_global: $global,
                    },)+
                }
            }
        }
    };
}

catalogue! {
    ProjectView, "project.view", "Projects", "View projects", Both, false, false;
    ProjectCreate, "project.create", "Projects", "Create projects", StudioOnly, true, true;
    ProjectEdit, "project.edit", "Projects", "Edit projects", StudioOnly, true, false;
    ProjectArchive, "project.archive", "Projects", "Archive projects", StudioOnly, true, false;
    MilestoneEdit, "milestone.edit", "Planning", "Edit milestones", StudioOnly, true, false;
    MilestoneViewInternalWork, "milestone.view_internal_work", "Planning", "View internal work on milestones", StudioOnly, false, false;
    TaskEdit, "task.edit", "Planning", "Edit tasks", StudioOnly, true, false;
    TaskAssign, "task.assign", "Planning", "Assign tasks", StudioOnly, true, false;
    PlanSend, "plan.send", "Planning", "Send the plan to the client", StudioOnly, true, false;
    PlanConfirm, "plan.confirm", "Planning", "Confirm the plan", ClientOnly, true, false;
    DateChangeRequest, "date_change.request", "Planning", "Request a date change", StudioOnly, true, false;
    DateChangeDecide, "date_change.decide", "Planning", "Decide on a date change", ClientOnly, true, false;
    ClientDecisionRecord, "client_decision.record", "Client decisions", "Record client decisions made outside the portal", StudioOnly, true, false;
    DelayFlagView, "delay_flag.view", "Planning", "View delay flags", StudioOnly, false, false;
    StudioNotePost, "studio_note.post", "Planning", "Post studio notes", StudioOnly, true, false;
    WorkStatusOwn, "work.status_own", "Planning", "Update the status of my own work", StudioOnly, true, false;
    ScheduleViewAll, "schedule.view_all", "Schedule", "View the whole schedule", StudioOnly, false, true;
    ScheduleEdit, "schedule.edit", "Schedule", "Edit the schedule", StudioOnly, true, true;
    VersionViewInternal, "version.view_internal", "Review", "View internal versions", StudioOnly, false, false;
    VersionViewShared, "version.view_shared", "Review", "View shared versions", Both, false, false;
    VersionUpload, "version.upload", "Review", "Upload versions", StudioOnly, true, false;
    VersionShare, "version.share", "Review", "Share versions", StudioOnly, true, false;
    VersionApprove, "version.approve", "Review", "Approve versions", ClientOnly, true, false;
    CommentCreate, "comment.create", "Review", "Create comments", Both, true, false;
    CommentAssign, "comment.assign", "Review", "Assign comments", StudioOnly, true, false;
    CommentResolveOwn, "comment.resolve_own", "Review", "Resolve own comments", StudioOnly, true, false;
    CommentResolveAny, "comment.resolve_any", "Review", "Resolve any comment", StudioOnly, true, false;
    FeedbackSend, "feedback.send", "Review", "Send feedback", ClientOnly, true, false;
    RoundMarkNotCounted, "round.mark_not_counted", "Review", "Mark a round as not counted", StudioOnly, true, false;
    ExtraRoundRequest, "extra_round.request", "Review", "Request an extra round", ClientOnly, true, false;
    ExtraRoundDecide, "extra_round.decide", "Review", "Decide on an extra round", StudioOnly, true, false;
    WatermarkManage, "watermark.manage", "Review", "Manage watermarks", StudioOnly, true, false;
    FilesViewInternal, "files.view_internal", "Files", "View internal files", StudioOnly, false, false;
    BriefUpload, "brief.upload", "Files", "Upload briefs", Both, true, false;
    FinalUpload, "final.upload", "Files", "Upload final files", StudioOnly, true, false;
    FinalDownload, "final.download", "Files", "Download final files", Both, false, false;
    PeopleViewArtistNames, "people.view_artist_names", "People", "View artist names", StudioOnly, false, false;
    PeopleViewClientContacts, "people.view_client_contacts", "People", "View client contacts", StudioOnly, false, false;
    ClientInvite, "client.invite", "People", "Invite client users", Both, true, false;
    UsersManage, "users.manage", "Admin", "Manage users", StudioOnly, true, true;
    RolesManage, "roles.manage", "Admin", "Manage roles", StudioOnly, true, true;
    SettingsManage, "settings.manage", "Admin", "Manage settings", StudioOnly, true, true;
    AuditView, "audit.view", "Admin", "View the audit log", StudioOnly, false, true;
    PreviewAsUse, "preview_as.use", "Admin", "Preview as another user", StudioOnly, false, true;
    // Plan 7
    NotifyDigest, "notify.digest", "Notifications", "Receive the daily studio summary", StudioOnly, false, true;
    AlertsReceive, "alerts.receive", "Notifications", "Receive system alerts", StudioOnly, false, true;
    // Plan 8: H3 decision-history export (D3). Lead and Admin by default; custom roles may get it.
    HistoryExport, "history.export", "Client decisions", "Export a project's decision history", StudioOnly, false, false;
    // Sales CRM (contract C1). Held through a sales grant or the studio role; Admin holds all.
    SalesUse, "sales.use", "Sales", "Use the sales area", StudioOnly, false, true;
    SalesSeeAll, "sales.see_all", "Sales", "See every sales record", StudioOnly, false, true;
    SalesAssign, "sales.assign", "Sales", "Assign and move leads", StudioOnly, true, true;
    SalesImport, "sales.import", "Sales", "Run lead imports", StudioOnly, true, true;
    SalesSettings, "sales.settings", "Sales", "Edit sales settings", StudioOnly, true, true;
    SalesNumbers, "sales.numbers", "Sales", "See team numbers", StudioOnly, false, true;
    SalesRecordingsAll, "sales.recordings_all", "Sales", "Listen to any call recording", StudioOnly, false, true;
    SalesCallingAdmin, "sales.calling_admin", "Sales", "Manage calling users", StudioOnly, true, true;
    // AI helper (design 5.5): Lead and Artist by default, Admin by being Admin; never a freelancer.
    AssistantUse, "assistant.use", "Assistant", "Use the AI helper", StudioOnly, false, true;
}

impl Cap {
    /// A sales capability (key `sales.*`): decided by [`crate::can::can`] from either grant.
    pub fn is_sales(self) -> bool {
        self.key().starts_with("sales.")
    }
}

/// A set of capabilities granted by a role.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapSet(BTreeSet<Cap>);

impl CapSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn contains(&self, cap: Cap) -> bool {
        self.0.contains(&cap)
    }

    pub fn insert(&mut self, cap: Cap) -> bool {
        self.0.insert(cap)
    }

    pub fn iter(&self) -> impl Iterator<Item = Cap> + '_ {
        self.0.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<Cap> for CapSet {
    fn from_iter<I: IntoIterator<Item = Cap>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

/// Capabilities that may be granted to client-side roles.
pub fn client_offerable_caps() -> Vec<Cap> {
    Cap::iter()
        .filter(|c| matches!(c.meta().sides, Sides::ClientOnly | Sides::Both))
        .collect()
}

/// Capabilities that may be granted to studio-side roles.
pub fn studio_offerable_caps() -> Vec<Cap> {
    Cap::iter()
        .filter(|c| matches!(c.meta().sides, Sides::StudioOnly | Sides::Both))
        .collect()
}
