//! Strongly typed identifiers (UUID v7 wrappers).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

macro_rules! id_type {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(transparent)]
        #[schema(value_type = String, format = Uuid)]
        pub struct $name(pub Uuid);

        impl $name {
            /// A fresh time-ordered (v7) identifier.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn as_uuid(&self) -> Uuid {
                self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id)
            }
        }

        impl From<$name> for Uuid {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

id_type!(
    StudioId,
    UserId,
    RoleId,
    ProjectId,
    ClientCompanyId,
    InvitationId,
    MilestoneId,
    TaskId,
    PlanSnapshotId,
    DateChangeId,
    TemplateId,
    DelayFlagId,
    VersionId,
    SlotId,
    VersionItemId,
    FileId,
    RenditionId,
    UploadId,
    JobId,
    OnBehalfId,
    HistoryEntryId,
    CommentId,
    RoundId,
    ApprovalId,
    ApprovalRequestId,
    ConflictFlagId,
    // Plan 7
    NoticeId,
    SendId,
    OutboxId,
    QcRequestId,
);
