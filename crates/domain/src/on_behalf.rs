//! Client decisions the studio records on the client's behalf (Plan 3B D1–D3). One primitive:
//! an agreement (how and when the client agreed, with a note the client reads verbatim) and a
//! `Decider` that says whether the client decided in the portal or the studio recorded it.

use chrono::{Months, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::can::can;
use crate::capability::Cap;
use crate::ids::{ProjectId, UserId};
use crate::principal::{Principal, Side};

/// Text enums stored in the database and used in the API (the `planning.rs` pattern).
macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            /// The text stored in the database and used in the API.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text { $($text => Some($name::$variant),)+ _ => None }
            }
        }
    };
}

text_enum!(
    /// How the client agreed outside the portal.
    Channel { Call = "call", Meeting = "meeting", Email = "email", Whatsapp = "whatsapp", Other = "other" }
);
text_enum!(
    /// What a record decides. Plan 4 (migration 0022): a recorded round (its subject is the
    /// round; approvals made in it and its extra-round request link the same record), a
    /// recorded whole-version approval (its subject is the version), and `extra_round_request`
    /// (reserved: a request's own record, subject the request).
    SubjectKind {
        PlanConfirmation = "plan_confirmation",
        DateChangeDecision = "date_change_decision",
        Round = "round",
        Approval = "approval",
        ExtraRoundRequest = "extra_round_request",
    }
);

/// The most characters an agreement note may have, after trimming.
pub const MAX_AGREEMENT_NOTE: usize = 300;

/// An agreement as the studio sent it, before validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgreementInput {
    pub via: String,
    pub agreed_on: NaiveDate,
    pub note: String,
}

/// How long before the project was created an agreement may date from (owner answer P-1:
/// projects carried over from before the portal were agreed earlier).
pub const AGREED_BEFORE_PROJECT_MONTHS: u32 = 12;

/// The earliest day an agreement may carry: a year before the project was created (IST).
pub fn earliest_agreed_on(project_created_ist: NaiveDate) -> NaiveDate {
    project_created_ist
        .checked_sub_months(Months::new(AGREED_BEFORE_PROJECT_MONTHS))
        .unwrap_or(NaiveDate::MIN)
}

/// A validated agreement: a known channel, a day not in the future and not more than a year
/// before the project, a trimmed note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agreement {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
}

/// Check an agreement against D3: a known channel; a note of 1–300 characters after trimming
/// with no control characters except newline (the client reads it verbatim); a day (IST) not
/// after today (`agreed_in_future`) and not more than a year before the project was created
/// (`agreed_too_long_ago`, owner answer P-1; it applies to every record path).
pub fn validate_agreement(
    a: &AgreementInput,
    today_ist: NaiveDate,
    project_created_ist: NaiveDate,
) -> Result<Agreement, &'static str> {
    let via = Channel::parse(&a.via).ok_or("bad_channel")?;
    let note = crate::text::normalise_newlines(&a.note);
    let note = note.trim();
    if note.is_empty() {
        return Err("agreement_note_required");
    }
    if note.chars().count() > MAX_AGREEMENT_NOTE {
        return Err("agreement_note_too_long");
    }
    if !note.chars().all(crate::text::multiline_char_ok) {
        return Err("agreement_bad_characters");
    }
    if a.agreed_on > today_ist {
        return Err("agreed_in_future");
    }
    if a.agreed_on < earliest_agreed_on(project_created_ist) {
        return Err("agreed_too_long_ago");
    }
    Ok(Agreement {
        via,
        agreed_on: a.agreed_on,
        note: note.to_string(),
    })
}

/// How the agreement reads in a sentence: "Confirmed by the studio on your behalf: agreed
/// on a call, 30 Nov".
pub fn via_phrase(c: Channel) -> &'static str {
    match c {
        Channel::Call => "on a call",
        Channel::Meeting => "in a meeting",
        Channel::Email => "by email",
        Channel::Whatsapp => "on WhatsApp",
        Channel::Other => "outside the portal",
    }
}

/// Who made a client decision: the client in the portal, or the studio recording what the
/// client agreed elsewhere. The decision's actor column holds `actor()`; a record exists
/// exactly when `on_behalf()` is `Some`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decider {
    Client {
        user: UserId,
    },
    Studio {
        recorder: UserId,
        agreement: Agreement,
    },
}

impl Decider {
    /// The user written to the decision's actor column.
    pub fn actor(&self) -> UserId {
        match self {
            Decider::Client { user } => *user,
            Decider::Studio { recorder, .. } => *recorder,
        }
    }

    /// The agreement, when the studio recorded the decision on the client's behalf.
    pub fn on_behalf(&self) -> Option<&Agreement> {
        match self {
            Decider::Client { .. } => None,
            Decider::Studio { agreement, .. } => Some(agreement),
        }
    }

    pub fn side(&self) -> Side {
        match self {
            Decider::Client { .. } => Side::Client,
            Decider::Studio { .. } => Side::Studio,
        }
    }
}

/// Whether this principal may record client decisions on this project: a studio user holding
/// `client_decision.record` there. A preview never may (the capability is mutating).
pub fn may_record(p: &Principal, project: ProjectId) -> bool {
    p.side == Side::Studio && can(p, Cap::ClientDecisionRecord, Some(project))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::{Cap, CapSet, studio_offerable_caps};
    use crate::ids::{ProjectId, RoleId, StudioId, UserId};
    use crate::principal::{Principal, ProjectScope, RoleGrant, Side};
    use chrono::NaiveDate;
    use std::collections::HashMap;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    const TODAY: (i32, u32, u32) = (2026, 11, 30);
    const CREATED: (i32, u32, u32) = (2026, 10, 1);

    fn input(via: &str, agreed_on: NaiveDate, note: &str) -> AgreementInput {
        AgreementInput {
            via: via.to_string(),
            agreed_on,
            note: note.to_string(),
        }
    }

    fn check(a: &AgreementInput) -> Result<Agreement, &'static str> {
        validate_agreement(
            a,
            d(TODAY.0, TODAY.1, TODAY.2),
            d(CREATED.0, CREATED.1, CREATED.2),
        )
    }

    #[test]
    fn agreement_validation_table() {
        let today = d(TODAY.0, TODAY.1, TODAY.2);
        let created = d(CREATED.0, CREATED.1, CREATED.2);
        for (key, channel) in [
            ("call", Channel::Call),
            ("meeting", Channel::Meeting),
            ("email", Channel::Email),
            ("whatsapp", Channel::Whatsapp),
            ("other", Channel::Other),
        ] {
            assert_eq!(Channel::parse(key), Some(channel));
            assert_eq!(channel.as_str(), key);
            assert_eq!(check(&input(key, today, "ok")).unwrap().via, channel);
        }
        assert_eq!(check(&input("phone", today, "ok")), Err("bad_channel"));
        assert_eq!(check(&input("Call", today, "ok")), Err("bad_channel"));

        assert_eq!(
            check(&input("call", today, "")),
            Err("agreement_note_required")
        );
        assert_eq!(
            check(&input("call", today, "   ")),
            Err("agreement_note_required")
        );
        let max = "é".repeat(MAX_AGREEMENT_NOTE);
        assert_eq!(MAX_AGREEMENT_NOTE, 300);
        assert_eq!(
            check(&input("call", today, &format!("  {max}  ")))
                .unwrap()
                .note,
            max
        );
        assert_eq!(
            check(&input("call", today, &format!("{max}x"))),
            Err("agreement_note_too_long")
        );
        assert_eq!(
            check(&input("call", today, "agreed\0")),
            Err("agreement_bad_characters")
        );
        assert_eq!(
            check(&input("call", today, "agreed\u{202e}then")),
            Err("agreement_bad_characters")
        );
        assert_eq!(
            check(&input("call", today, "agreed\non the call"))
                .unwrap()
                .note,
            "agreed\non the call"
        );

        assert_eq!(check(&input("call", today, "ok")).unwrap().agreed_on, today);
        assert_eq!(
            check(&input("call", today.succ_opt().unwrap(), "ok")),
            Err("agreed_in_future")
        );
        assert_eq!(
            check(&input("call", created, "ok")).unwrap().agreed_on,
            created
        );
        // Up to a year before the project was created (P-1), never earlier.
        let earliest = d(CREATED.0 - 1, CREATED.1, CREATED.2);
        assert_eq!(earliest_agreed_on(created), earliest);
        assert_eq!(
            check(&input("call", created.pred_opt().unwrap(), "ok"))
                .unwrap()
                .agreed_on,
            created.pred_opt().unwrap()
        );
        assert_eq!(
            check(&input("call", earliest, "ok")).unwrap().agreed_on,
            earliest
        );
        assert_eq!(
            check(&input("call", earliest.pred_opt().unwrap(), "ok")),
            Err("agreed_too_long_ago")
        );
        // A leap day a year on: the earliest day is the 28th.
        assert_eq!(earliest_agreed_on(d(2029, 2, 28)), d(2028, 2, 28));
        assert_eq!(earliest_agreed_on(d(2028, 2, 29)), d(2027, 2, 28));

        assert_eq!(
            check(&input("email", today, "  Agreed by email with Priya.  ")),
            Ok(Agreement {
                via: Channel::Email,
                agreed_on: today,
                note: "Agreed by email with Priya.".to_string(),
            })
        );
    }

    #[test]
    fn via_phrases() {
        assert_eq!(via_phrase(Channel::Call), "on a call");
        assert_eq!(via_phrase(Channel::Meeting), "in a meeting");
        assert_eq!(via_phrase(Channel::Email), "by email");
        assert_eq!(via_phrase(Channel::Whatsapp), "on WhatsApp");
        assert_eq!(via_phrase(Channel::Other), "outside the portal");
    }

    #[test]
    fn subject_kinds_round_trip() {
        for (key, kind) in [
            ("plan_confirmation", SubjectKind::PlanConfirmation),
            ("date_change_decision", SubjectKind::DateChangeDecision),
            ("round", SubjectKind::Round),
            ("approval", SubjectKind::Approval),
            ("extra_round_request", SubjectKind::ExtraRoundRequest),
        ] {
            assert_eq!(SubjectKind::parse(key), Some(kind));
            assert_eq!(kind.as_str(), key);
            assert_eq!(serde_json::to_string(&kind).unwrap(), format!("\"{key}\""));
        }
        assert_eq!(SubjectKind::parse("nonsense"), None);
    }

    #[test]
    fn decider_reports_actor_and_side() {
        let client = UserId::new();
        let c = Decider::Client { user: client };
        assert_eq!(c.actor(), client);
        assert_eq!(c.on_behalf(), None);
        assert_eq!(c.side(), Side::Client);

        let recorder = UserId::new();
        let agreement = Agreement {
            via: Channel::Call,
            agreed_on: d(2026, 11, 30),
            note: "agreed on a call".to_string(),
        };
        let s = Decider::Studio {
            recorder,
            agreement: agreement.clone(),
        };
        assert_eq!(s.actor(), recorder);
        assert_eq!(s.on_behalf(), Some(&agreement));
        assert_eq!(s.side(), Side::Studio);
    }

    fn grant(caps: impl IntoIterator<Item = Cap>, scope: ProjectScope) -> RoleGrant {
        RoleGrant {
            role_id: RoleId::new(),
            caps: caps.into_iter().collect::<CapSet>(),
            scope,
        }
    }

    fn studio(role: RoleGrant, memberships: HashMap<ProjectId, RoleGrant>) -> Principal {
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

    /// The built-in Lead: every studio capability except the admin ones (db `roles.rs`).
    fn lead() -> Principal {
        let excluded = [
            Cap::UsersManage,
            Cap::RolesManage,
            Cap::SettingsManage,
            Cap::AuditView,
            Cap::PreviewAsUse,
        ];
        studio(
            grant(
                studio_offerable_caps()
                    .into_iter()
                    .filter(|c| !excluded.contains(c)),
                ProjectScope::All,
            ),
            HashMap::new(),
        )
    }

    #[test]
    fn may_record_table() {
        let project = ProjectId::new();
        let other = ProjectId::new();

        let admin = studio(
            grant(studio_offerable_caps(), ProjectScope::All),
            HashMap::new(),
        );
        assert!(may_record(&admin, project));
        assert!(may_record(&lead(), project));

        let artist_caps = [Cap::ProjectView, Cap::VersionUpload, Cap::FinalDownload];
        let artist = studio(
            grant(artist_caps, ProjectScope::Assigned),
            HashMap::from([(project, grant(artist_caps, ProjectScope::Assigned))]),
        );
        assert!(!may_record(&artist, project));

        // A client principal holding the key in stored data: StudioOnly keeps it out.
        let client = Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Client,
            studio_role: None,
            memberships: HashMap::from([(
                project,
                grant(
                    [
                        Cap::ProjectView,
                        Cap::PlanConfirm,
                        Cap::ClientDecisionRecord,
                    ],
                    ProjectScope::Assigned,
                ),
            )]),
            preview_of: None,
            sales_role: None,
        };
        assert!(!may_record(&client, project));

        let mut preview = lead();
        preview.preview_of = Some(UserId::new());
        assert!(!may_record(&preview, project));

        let custom_caps = [Cap::ProjectView, Cap::ClientDecisionRecord];
        let custom = studio(
            grant(custom_caps, ProjectScope::Assigned),
            HashMap::from([(project, grant(custom_caps, ProjectScope::Assigned))]),
        );
        assert!(may_record(&custom, project));
        assert!(!may_record(&custom, other));
    }
}
