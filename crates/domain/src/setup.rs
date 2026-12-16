//! The setup checklist (UI redesign, Part 3): what is left to set up, for the people who can act
//! on it.
//!
//! Pure: the caller (`GET /api/setup`) reads the facts as the asking person and passes them in;
//! who sees which item and what each item says are decided here.
//!
//! | Item | Who sees it | Done when |
//! |---|---|---|
//! | `google` | sales people (`sales.use`) | their own Google connection is connected |
//! | `calling_reps` | `sales.calling_admin` | every active rep has a softphone set up at the provider (the on/off switch does not matter) |
//! | `calling_server` | the Admin (`settings.manage`) | no required calling setting is missing |
//! | `whatsapp_real` | the Admin | WhatsApp is not the stand-in |
//! | `email_notices` | the Admin | email notices are on and go through the real provider |
//! | `apollo` | `sales.import` | the Apollo key is present |
//! | `ai_helper` | the Admin | the AI helper's key is present (its on/off switch is not a to-do) |
//! | `invite_team` | `users.manage` | more than one active studio person |
//!
//! A detail is a plain sentence. It names server settings by name and never carries a value:
//! a name is written only if it is one of [`SETTING_NAMES`], so a value handed in by mistake is
//! left out.

use serde::Serialize;

use crate::can::can;
use crate::capability::Cap;
use crate::principal::Principal;

/// The server settings a detail may name. Nothing else is ever written into a detail.
pub const SETTING_NAMES: [&str; 13] = [
    "EXOTEL_VOIP_ACCOUNT_SID",
    "EXOTEL_VOIP_CUSTOMER_ID",
    "EXOTEL_VOIP_API_KEY",
    "EXOTEL_VOIP_API_TOKEN",
    "EXOTEL_VOIP_APP_ID",
    "EXOTEL_VOIP_APP_SECRET",
    "EXOTEL_VOIP_WEBHOOK_KEY",
    "EXOTEL_VOIP_SIP_KEY",
    "WHATSAPP_PROVIDER",
    "NOTIFY_EMAIL",
    "EMAIL_PROVIDER",
    "APOLLO_API_KEY",
    "GEMINI_API_KEY",
];

/// The items, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemId {
    Google,
    CallingReps,
    CallingServer,
    WhatsappReal,
    EmailNotices,
    Apollo,
    AiHelper,
    InviteTeam,
}

impl ItemId {
    pub const ALL: [ItemId; 8] = [
        ItemId::Google,
        ItemId::CallingReps,
        ItemId::CallingServer,
        ItemId::WhatsappReal,
        ItemId::EmailNotices,
        ItemId::Apollo,
        ItemId::AiHelper,
        ItemId::InviteTeam,
    ];

    pub fn key(self) -> &'static str {
        match self {
            ItemId::Google => "google",
            ItemId::CallingReps => "calling_reps",
            ItemId::CallingServer => "calling_server",
            ItemId::WhatsappReal => "whatsapp_real",
            ItemId::EmailNotices => "email_notices",
            ItemId::Apollo => "apollo",
            ItemId::AiHelper => "ai_helper",
            ItemId::InviteTeam => "invite_team",
        }
    }

    /// The item's name on screen (the spec's wording).
    fn label(self) -> &'static str {
        match self {
            ItemId::Google => "Connect your Google account",
            ItemId::CallingReps => "Set up calling for each rep",
            ItemId::CallingServer => "Calling is set up on the server",
            ItemId::WhatsappReal => "WhatsApp sends real messages",
            ItemId::EmailNotices => "Email notices are on",
            ItemId::Apollo => "Apollo is connected",
            ItemId::AiHelper => "The AI helper is ready",
            ItemId::InviteTeam => "Invite your team",
        }
    }

    /// The settings page that fixes it; `None` for what only the server's owner can change.
    fn href(self) -> Option<&'static str> {
        match self {
            ItemId::Google => Some("/settings/email"),
            ItemId::CallingReps => Some("/settings/sales/calling"),
            ItemId::InviteTeam => Some("/settings/people?invite=1"),
            _ => None,
        }
    }

    /// Only the person who runs the server can fix it (a server setting).
    fn owner_only(self) -> bool {
        self.href().is_none()
    }
}

/// The rights that decide which items a person sees.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rights {
    /// `sales.use`: a sales person.
    pub sales_use: bool,
    /// `sales.calling_admin`.
    pub calling_admin: bool,
    /// `settings.manage`: the Admin's own right over the server and system pages (Health).
    pub settings_manage: bool,
    /// `sales.import`.
    pub sales_import: bool,
    /// `users.manage`.
    pub users_manage: bool,
}

impl Rights {
    pub fn of(p: &Principal) -> Self {
        Rights {
            sales_use: can(p, Cap::SalesUse, None),
            calling_admin: can(p, Cap::SalesCallingAdmin, None),
            settings_manage: can(p, Cap::SettingsManage, None),
            sales_import: can(p, Cap::SalesImport, None),
            users_manage: can(p, Cap::UsersManage, None),
        }
    }

    /// The items this person sees, in order.
    pub fn items(self) -> Vec<ItemId> {
        ItemId::ALL
            .into_iter()
            .filter(|id| match id {
                ItemId::Google => self.sales_use,
                ItemId::CallingReps => self.calling_admin,
                ItemId::Apollo => self.sales_import,
                ItemId::InviteTeam => self.users_manage,
                ItemId::CallingServer
                | ItemId::WhatsappReal
                | ItemId::EmailNotices
                | ItemId::AiHelper => self.settings_manage,
            })
            .collect()
    }
}

/// The person's own Google connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Google {
    #[default]
    NotConnected,
    /// The connection exists but Google stopped accepting it.
    NeedsReconnect,
    Connected,
}

/// What the items are decided from. Only the facts of the items shown need to be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub google: Google,
    /// Active reps with a softphone set up at the provider.
    pub reps_set_up: usize,
    /// Active reps.
    pub reps: usize,
    /// The required calling settings the server lacks, by name.
    pub calling_missing: Vec<String>,
    /// WhatsApp goes through the real provider (not the stand-in).
    pub whatsapp_real: bool,
    /// `NOTIFY_EMAIL` is on.
    pub notify_email_on: bool,
    /// Email goes through the real provider (not the capture stand-in).
    pub email_real: bool,
    /// `APOLLO_API_KEY` is present.
    pub apollo_key: bool,
    /// `GEMINI_API_KEY` is present.
    pub ai_key: bool,
    /// Active studio people.
    pub active_people: usize,
}

/// One item of the checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct SetupItem {
    /// `google`, `calling_reps`, `calling_server`, `whatsapp_real`, `email_notices`, `apollo`,
    /// `ai_helper` or `invite_team`.
    pub id: &'static str,
    pub label: &'static str,
    pub done: bool,
    /// One plain sentence: what is missing and why it matters, or that it is done. Names server
    /// settings, never their values.
    pub detail: String,
    /// The settings page that fixes it; `null` when only the server's owner can.
    pub href: Option<&'static str>,
    /// Only the person who runs the server can fix it.
    pub owner_only: bool,
}

/// `names` that are known setting names, in order, each once.
fn known(names: &[String]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for n in names {
        if let Some(k) = SETTING_NAMES.iter().find(|k| **k == n.trim())
            && !out.contains(k)
        {
            out.push(k);
        }
    }
    out
}

fn reps_line(set_up: usize, reps: usize) -> String {
    if reps == 1 {
        format!("{set_up} of 1 rep is set up")
    } else {
        format!("{set_up} of {reps} reps are set up")
    }
}

/// `(done, detail)` of one item.
fn decide(id: ItemId, f: &Facts) -> (bool, String) {
    match id {
        ItemId::Google => match f.google {
            Google::Connected => (true, "Your Google account is connected.".into()),
            Google::NeedsReconnect => (
                false,
                "Google stopped accepting your connection: connect it again to keep your mail \
                 and meetings with each lead."
                    .into(),
            ),
            Google::NotConnected => (
                false,
                "Connect it so your mail and meetings with each lead show on the lead.".into(),
            ),
        },
        ItemId::CallingReps => {
            if f.reps == 0 {
                (true, "There are no reps yet.".into())
            } else {
                (f.reps_set_up >= f.reps, reps_line(f.reps_set_up, f.reps))
            }
        }
        ItemId::CallingServer => {
            if f.calling_missing.is_empty() {
                (true, "Calling is set up on the server.".into())
            } else {
                let names = known(&f.calling_missing);
                let detail = if names.is_empty() {
                    "Some calling settings are missing on the server.".to_string()
                } else {
                    format!("Missing on the server: {}", names.join(", "))
                };
                (false, detail)
            }
        }
        ItemId::WhatsappReal => {
            if f.whatsapp_real {
                (true, "WhatsApp sends real messages.".into())
            } else {
                (
                    false,
                    "WhatsApp runs on the stand-in, so no message reaches anyone. Set on the \
                     server: WHATSAPP_PROVIDER"
                        .into(),
                )
            }
        }
        ItemId::EmailNotices => {
            let mut off = Vec::new();
            if !f.notify_email_on {
                off.push("NOTIFY_EMAIL");
            }
            if !f.email_real {
                off.push("EMAIL_PROVIDER");
            }
            if off.is_empty() {
                (true, "Email notices are on.".into())
            } else {
                (
                    false,
                    format!(
                        "No notice reaches anyone by email. Set on the server: {}",
                        off.join(", ")
                    ),
                )
            }
        }
        ItemId::Apollo => {
            if f.apollo_key {
                (true, "Apollo is connected.".into())
            } else {
                (
                    false,
                    "Without it, lists cannot be filled from Apollo. Missing on the server: \
                     APOLLO_API_KEY"
                        .into(),
                )
            }
        }
        ItemId::AiHelper => {
            if f.ai_key {
                (true, "The AI helper has its key.".into())
            } else {
                (
                    false,
                    "Without it, the AI helper cannot answer. Missing on the server: \
                     GEMINI_API_KEY"
                        .into(),
                )
            }
        }
        ItemId::InviteTeam => {
            if f.active_people > 1 {
                (
                    true,
                    format!("{} people are active in the studio.", f.active_people),
                )
            } else {
                (
                    false,
                    "You are the only person in the studio so far: invite the people you work \
                     with."
                        .into(),
                )
            }
        }
    }
}

/// The items `ids`, decided from `facts`.
pub fn build(ids: &[ItemId], facts: &Facts) -> Vec<SetupItem> {
    ids.iter()
        .map(|&id| {
            let (done, detail) = decide(id, facts);
            SetupItem {
                id: id.key(),
                label: id.label(),
                done,
                detail,
                href: id.href(),
                owner_only: id.owner_only(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Rights {
        Rights {
            sales_use: true,
            calling_admin: true,
            settings_manage: true,
            sales_import: true,
            users_manage: true,
        }
    }

    fn keys(r: Rights) -> Vec<&'static str> {
        r.items().into_iter().map(ItemId::key).collect()
    }

    fn one(id: ItemId, f: &Facts) -> SetupItem {
        build(&[id], f).remove(0)
    }

    #[test]
    fn each_right_shows_its_items_in_order() {
        assert_eq!(
            keys(all()),
            [
                "google",
                "calling_reps",
                "calling_server",
                "whatsapp_real",
                "email_notices",
                "apollo",
                "ai_helper",
                "invite_team"
            ]
        );
        assert_eq!(
            keys(Rights {
                sales_use: true,
                ..Rights::default()
            }),
            ["google"]
        );
        assert_eq!(
            keys(Rights {
                sales_use: true,
                calling_admin: true,
                sales_import: true,
                ..Rights::default()
            }),
            ["google", "calling_reps", "apollo"]
        );
        assert_eq!(
            keys(Rights {
                users_manage: true,
                ..Rights::default()
            }),
            ["invite_team"]
        );
        assert!(keys(Rights::default()).is_empty());
    }

    #[test]
    fn labels_links_and_owner_only() {
        let items = build(&ItemId::ALL, &Facts::default());
        let got: Vec<(&str, &str, Option<&str>, bool)> = items
            .iter()
            .map(|i| (i.id, i.label, i.href, i.owner_only))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "google",
                    "Connect your Google account",
                    Some("/settings/email"),
                    false
                ),
                (
                    "calling_reps",
                    "Set up calling for each rep",
                    Some("/settings/sales/calling"),
                    false
                ),
                (
                    "calling_server",
                    "Calling is set up on the server",
                    None,
                    true
                ),
                ("whatsapp_real", "WhatsApp sends real messages", None, true),
                ("email_notices", "Email notices are on", None, true),
                ("apollo", "Apollo is connected", None, true),
                ("ai_helper", "The AI helper is ready", None, true),
                (
                    "invite_team",
                    "Invite your team",
                    Some("/settings/people?invite=1"),
                    false
                ),
            ]
        );
    }

    #[test]
    fn reps_count_says_how_many_are_set_up() {
        let f = |set_up, reps| Facts {
            reps_set_up: set_up,
            reps,
            ..Facts::default()
        };
        let i = one(ItemId::CallingReps, &f(1, 2));
        assert!(!i.done);
        assert_eq!(i.detail, "1 of 2 reps are set up");
        let i = one(ItemId::CallingReps, &f(2, 2));
        assert!(i.done);
        assert_eq!(i.detail, "2 of 2 reps are set up");
        assert_eq!(
            one(ItemId::CallingReps, &f(0, 1)).detail,
            "0 of 1 rep is set up"
        );
        assert_eq!(
            one(ItemId::CallingReps, &f(1, 1)).detail,
            "1 of 1 rep is set up"
        );
        assert!(one(ItemId::CallingReps, &f(0, 0)).done);
    }

    #[test]
    fn calling_server_names_what_is_missing() {
        let done = one(ItemId::CallingServer, &Facts::default());
        assert!(done.done);
        let f = Facts {
            calling_missing: vec![
                "EXOTEL_VOIP_API_KEY".into(),
                "EXOTEL_VOIP_APP_SECRET".into(),
            ],
            ..Facts::default()
        };
        let i = one(ItemId::CallingServer, &f);
        assert!(!i.done);
        assert_eq!(
            i.detail,
            "Missing on the server: EXOTEL_VOIP_API_KEY, EXOTEL_VOIP_APP_SECRET"
        );
    }

    #[test]
    fn server_items_follow_the_facts() {
        let off = Facts::default();
        for id in [
            ItemId::WhatsappReal,
            ItemId::EmailNotices,
            ItemId::Apollo,
            ItemId::AiHelper,
        ] {
            assert!(!one(id, &off).done, "{id:?}");
        }
        assert_eq!(
            one(ItemId::EmailNotices, &off).detail,
            "No notice reaches anyone by email. Set on the server: NOTIFY_EMAIL, EMAIL_PROVIDER"
        );
        let half = Facts {
            notify_email_on: true,
            ..Facts::default()
        };
        let i = one(ItemId::EmailNotices, &half);
        assert!(!i.done);
        assert!(i.detail.ends_with("Set on the server: EMAIL_PROVIDER"));
        let on = Facts {
            whatsapp_real: true,
            notify_email_on: true,
            email_real: true,
            apollo_key: true,
            ai_key: true,
            ..Facts::default()
        };
        for id in [
            ItemId::WhatsappReal,
            ItemId::EmailNotices,
            ItemId::Apollo,
            ItemId::AiHelper,
        ] {
            assert!(one(id, &on).done, "{id:?}");
        }
    }

    #[test]
    fn google_and_team() {
        assert!(!one(ItemId::Google, &Facts::default()).done);
        let re = Facts {
            google: Google::NeedsReconnect,
            ..Facts::default()
        };
        assert!(!one(ItemId::Google, &re).done);
        let ok = Facts {
            google: Google::Connected,
            ..Facts::default()
        };
        assert!(one(ItemId::Google, &ok).done);
        let alone = Facts {
            active_people: 1,
            ..Facts::default()
        };
        assert!(!one(ItemId::InviteTeam, &alone).done);
        let two = Facts {
            active_people: 2,
            ..Facts::default()
        };
        assert!(one(ItemId::InviteTeam, &two).done);
    }

    #[test]
    fn details_never_carry_a_value() {
        // A value handed in where a name belongs (or a name with its value) is never written.
        let secret = "sk_live_9f8e7d6c5b4a";
        let f = Facts {
            calling_missing: vec![
                secret.into(),
                format!("EXOTEL_VOIP_API_KEY={secret}"),
                "EXOTEL_VOIP_APP_ID".into(),
            ],
            ..Facts::default()
        };
        let items = build(&ItemId::ALL, &f);
        for i in &items {
            assert!(!i.detail.contains(secret), "{}: {}", i.id, i.detail);
            assert!(!i.detail.contains('='), "{}: {}", i.id, i.detail);
        }
        let server = items.iter().find(|i| i.id == "calling_server").unwrap();
        assert_eq!(server.detail, "Missing on the server: EXOTEL_VOIP_APP_ID");
        // Nothing but values: the item still says something is missing, and names nothing.
        let only = Facts {
            calling_missing: vec![secret.into()],
            ..Facts::default()
        };
        let i = one(ItemId::CallingServer, &only);
        assert!(!i.done);
        assert_eq!(i.detail, "Some calling settings are missing on the server.");
        // Every upper-case word of every detail, in every state, is a known setting name.
        for f in [
            Facts::default(),
            Facts {
                calling_missing: SETTING_NAMES.iter().map(|s| s.to_string()).collect(),
                ..Facts::default()
            },
        ] {
            for i in build(&ItemId::ALL, &f) {
                for w in i
                    .detail
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                {
                    if w.len() > 3 && w.chars().all(|c| c.is_ascii_uppercase() || c == '_') {
                        assert!(SETTING_NAMES.contains(&w), "{}: {w}", i.id);
                    }
                }
            }
        }
    }
}
