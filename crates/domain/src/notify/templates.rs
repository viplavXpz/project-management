//! The WhatsApp notification templates, drafted for Meta approval (Plan 7, "WhatsApp
//! templates"). The owner submits them; the bodies here are pinned to the plan's table so the
//! approved text and the code cannot drift. All are category UTILITY, language
//! `WHATSAPP_NOTIFY_LANGUAGE` (default `en`), no header, footer [`FOOTER`], and one URL button
//! "Open" whose dynamic suffix is the notice id (`https://<APP_HOST>/n/{{1}}`).

/// One template draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Template {
    pub name: &'static str,
    /// Positional body parameters (`{{1}}` … `{{params}}`).
    pub params: usize,
    pub body: &'static str,
    /// The sample values Meta asks for with the submission, one per parameter.
    pub samples: &'static [&'static str],
}

pub const FOOTER: &str = "Xperienz studio portal";
pub const BUTTON_LABEL: &str = "Open";
/// The URL button with its dynamic suffix; `<APP_HOST>` is the final domain (owner task).
pub const BUTTON_URL: &str = "https://<APP_HOST>/n/{{1}}";

/// The 17 templates of the plan's table as the fix round left them (the date-change answer is
/// split into approved and declined, P-6), `xp_client_ready` (UX redesign S1), `xp_qc_request` and
/// `xp_qc_answer` (the team runs itself), then `xp_test` (ruling F-R4): 21 in all.
pub const ALL: &[Template] = &[
    Template {
        name: "xp_review_ready",
        params: 4,
        body: "Hi {{1}}, a new version of {{2}} is ready for your review: {{3}}. Please send your feedback {{4}}. Tap the button to open it.",
        samples: &["Asha", "Lumen film", "Lighting V3", "by Tue 2 Dec"],
    },
    Template {
        name: "xp_plan_ready",
        params: 3,
        body: "Hi {{1}}, the studio has sent the plan for {{2}}. Please check the dates and confirm it {{3}}. Tap the button to open it.",
        samples: &["Asha", "Lumen film", "by Fri 4 Dec"],
    },
    Template {
        name: "xp_date_change_request",
        params: 7,
        body: "Hi {{1}}, the studio would like to move {{2}} in {{3}} from {{4}} to {{5}}. The reason given: {{6}}. Please answer {{7}}. Tap the button to approve or decline the new date.",
        samples: &[
            "Asha",
            "Lighting review",
            "Lumen film",
            "Fri 12 Dec",
            "Mon 15 Dec",
            "The new pack shots arrived late.",
            "by Fri 4 Dec",
        ],
    },
    Template {
        name: "xp_extra_round_decided",
        params: 4,
        body: "Hi {{1}}, your request for an extra review round on {{2}} in {{3}} was {{4}}. The details are in the portal.",
        samples: &["Asha", "Lighting", "Lumen film", "approved"],
    },
    Template {
        name: "xp_finals_ready",
        params: 3,
        body: "Hi {{1}}, the final files for {{2}} are ready to download: {{3}}. Tap the button to open them.",
        samples: &["Asha", "Lumen film", "Final 1"],
    },
    Template {
        name: "xp_finals_withdrawn",
        params: 4,
        body: "Hi {{1}}, the studio took back {{2}} in {{3}}. Reason: {{4}}. Your studio contact can tell you more.",
        samples: &[
            "Asha",
            "Final 1",
            "Lumen film",
            "A frame was missing in the 4K master",
        ],
    },
    Template {
        name: "xp_recorded_for_you",
        params: 4,
        body: "Added by the studio: {{1}}, agreed {{2}}, {{3}}. Note from the studio: \"{{4}}\". If this isn't right, reply to the studio.",
        samples: &[
            "approval of the plan for Lumen film",
            "on a call",
            "Tue 2 Dec",
            "Asha confirmed all dates on the Monday call",
        ],
    },
    Template {
        name: "xp_studio_note",
        params: 3,
        body: "Hi {{1}}, you have a new note from the studio about {{2}}. The note says: \"{{3}}\". Tap the button to see your project.",
        samples: &[
            "Asha",
            "Lumen film",
            "Lighting moves to Monday because of the holiday",
        ],
    },
    Template {
        name: "xp_reminder",
        params: 4,
        body: "Hi {{1}}, a friendly reminder about {{2}}: {{3}}, {{4}}. Tap the button to open the portal.",
        samples: &[
            "Asha",
            "Lumen film",
            "your feedback on Lighting V3",
            "2 working days late, your delivery may move",
        ],
    },
    Template {
        name: "xp_feedback_arrived",
        params: 4,
        body: "Feedback for {{1}}: round {{2}} on {{3}} arrived with {{4}}. Tap the button to open the review.",
        samples: &["Lumen film", "2", "Lighting V3", "9 changes"],
    },
    Template {
        name: "xp_client_approved",
        params: 3,
        body: "Hi {{1}}, good news: the client approved {{2}} in {{3}}. Tap the button to see it.",
        samples: &["Lena", "Lighting V3", "Lumen film"],
    },
    Template {
        name: "xp_extra_round_requested",
        params: 4,
        body: "Extra round asked in {{1}}: the client sent round {{2}} on {{3}}, over the limit of {{4}}. Please approve or decline it.",
        samples: &["Lumen film", "4", "Lighting", "3"],
    },
    Template {
        name: "xp_plan_confirmed",
        params: 3,
        body: "Plan confirmed in {{1}}: {{2}} confirmed the plan on {{3}}. Tap the button to see it.",
        samples: &["Lumen film", "Asha", "Tue 2 Dec"],
    },
    Template {
        name: "xp_date_change_approved",
        params: 3,
        body: "Date change approved in {{1}}: the client agreed to move {{2}} to {{3}}. Tap the button to see the new date.",
        samples: &["Lumen film", "Lighting review", "Mon 15 Dec"],
    },
    Template {
        name: "xp_date_change_declined",
        params: 3,
        body: "Date change declined in {{1}}: the client did not agree to move {{2}} to {{3}}. The date stays as it was. Tap the button to see the project.",
        samples: &["Lumen film", "Lighting review", "Mon 15 Dec"],
    },
    Template {
        name: "xp_assigned",
        params: 2,
        body: "New work in {{1}}: {{2}} assigned to you. Tap the button to see your list.",
        samples: &["Lumen film", "3 client changes on Lighting"],
    },
    Template {
        name: "xp_admin_alert",
        params: 3,
        body: "Hi {{1}}, the Xperienz studio portal needs a look: {{2}}. {{3}} Tap the button to open the admin pages.",
        samples: &[
            "Lena",
            "Backups failing",
            "The nightly backup has failed twice in a row.",
        ],
    },
    Template {
        name: "xp_client_ready",
        params: 4,
        body: "Hi {{1}}, {{2}} has finished commenting on {{3}} in {{4}}. Tap the button to read the comments and send them to the studio.",
        samples: &["Riya", "Dev", "Hero film V1", "Lumen film"],
    },
    Template {
        name: "xp_qc_request",
        params: 4,
        body: "Hi {{1}}, {{2}} asks you to check {{3}} in {{4}}. Tap the button to open it.",
        samples: &["Meera", "Arjun Mehta", "Film, Draft 2", "Lumen film"],
    },
    Template {
        name: "xp_qc_answer",
        params: 4,
        body: "Hi {{1}}, the QC of {{2}} in {{3}} is done: {{4}}. Tap the button to open it.",
        samples: &[
            "Arjun",
            "Film, Draft 2",
            "Lumen film",
            "passed by Meera Nair",
        ],
    },
    Template {
        name: "xp_test",
        params: 1,
        body: "Hi {{1}}, this is a test message from the Xperienz studio portal. If you can read it, messages reach you here. Tap the button to open your notification settings.",
        samples: &["Asha"],
    },
];

/// The invitation of a client person to a project (UX redesign S3). Not a notification: the API
/// sends it, so it is not in [`ALL`] (which the notifier requires to be approved) and has its own
/// button, [`INVITATION_BUTTON_URL`]. Its name goes into `WHATSAPP_PROJECT_INVITE_TEMPLATE` once
/// Meta has approved it; until then invitations use `WHATSAPP_INVITE_TEMPLATE` (two parameters:
/// the inviter and the link), which also stays the template for studio people.
pub const PROJECT_INVITATION: Template = Template {
    name: "xp_project_invitation",
    params: 4,
    body: "Hi {{1}}, {{2}} invited you to {{3}} in the Xperienz studio portal. First: {{4}}. Tap the button and sign in with this phone number.",
    samples: &[
        "Asha",
        "Lena",
        "Lumen film",
        "check the plan and confirm it by Fri 4 Dec",
    ],
};

/// The invitation's URL button; `{{1}}` is the project id and what follows it
/// (`{id}/versions/{version}`, `{id}#plan`).
pub const INVITATION_BUTTON_URL: &str = "https://<APP_HOST>/projects/{{1}}";

/// The template called `name`.
pub fn get(name: &str) -> Option<&'static Template> {
    ALL.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::catalogue::{EventKey, spec};
    use std::collections::BTreeSet;
    use strum::IntoEnumIterator;

    /// The plan's table, verbatim (name, body). A change here is a change to what the owner
    /// submitted to Meta.
    const PLAN: &[(&str, &str)] = &[
        (
            "xp_review_ready",
            "Hi {{1}}, a new version of {{2}} is ready for your review: {{3}}. Please send your feedback {{4}}. Tap the button to open it.",
        ),
        (
            "xp_plan_ready",
            "Hi {{1}}, the studio has sent the plan for {{2}}. Please check the dates and confirm it {{3}}. Tap the button to open it.",
        ),
        (
            "xp_date_change_request",
            "Hi {{1}}, the studio would like to move {{2}} in {{3}} from {{4}} to {{5}}. The reason given: {{6}}. Please answer {{7}}. Tap the button to approve or decline the new date.",
        ),
        (
            "xp_extra_round_decided",
            "Hi {{1}}, your request for an extra review round on {{2}} in {{3}} was {{4}}. The details are in the portal.",
        ),
        (
            "xp_finals_ready",
            "Hi {{1}}, the final files for {{2}} are ready to download: {{3}}. Tap the button to open them.",
        ),
        (
            "xp_finals_withdrawn",
            "Hi {{1}}, the studio took back {{2}} in {{3}}. Reason: {{4}}. Your studio contact can tell you more.",
        ),
        (
            "xp_recorded_for_you",
            "Added by the studio: {{1}}, agreed {{2}}, {{3}}. Note from the studio: \"{{4}}\". If this isn't right, reply to the studio.",
        ),
        (
            "xp_studio_note",
            "Hi {{1}}, you have a new note from the studio about {{2}}. The note says: \"{{3}}\". Tap the button to see your project.",
        ),
        (
            "xp_reminder",
            "Hi {{1}}, a friendly reminder about {{2}}: {{3}}, {{4}}. Tap the button to open the portal.",
        ),
        (
            "xp_feedback_arrived",
            "Feedback for {{1}}: round {{2}} on {{3}} arrived with {{4}}. Tap the button to open the review.",
        ),
        (
            "xp_client_approved",
            "Hi {{1}}, good news: the client approved {{2}} in {{3}}. Tap the button to see it.",
        ),
        (
            "xp_extra_round_requested",
            "Extra round asked in {{1}}: the client sent round {{2}} on {{3}}, over the limit of {{4}}. Please approve or decline it.",
        ),
        (
            "xp_plan_confirmed",
            "Plan confirmed in {{1}}: {{2}} confirmed the plan on {{3}}. Tap the button to see it.",
        ),
        (
            "xp_date_change_approved",
            "Date change approved in {{1}}: the client agreed to move {{2}} to {{3}}. Tap the button to see the new date.",
        ),
        (
            "xp_date_change_declined",
            "Date change declined in {{1}}: the client did not agree to move {{2}} to {{3}}. The date stays as it was. Tap the button to see the project.",
        ),
        (
            "xp_assigned",
            "New work in {{1}}: {{2}} assigned to you. Tap the button to see your list.",
        ),
        (
            "xp_admin_alert",
            "Hi {{1}}, the Xperienz studio portal needs a look: {{2}}. {{3}} Tap the button to open the admin pages.",
        ),
        (
            "xp_client_ready",
            "Hi {{1}}, {{2}} has finished commenting on {{3}} in {{4}}. Tap the button to read the comments and send them to the studio.",
        ),
        (
            "xp_qc_request",
            "Hi {{1}}, {{2}} asks you to check {{3}} in {{4}}. Tap the button to open it.",
        ),
        (
            "xp_qc_answer",
            "Hi {{1}}, the QC of {{2}} in {{3}} is done: {{4}}. Tap the button to open it.",
        ),
    ];

    /// Templates an event picks by its facts: the catalogue names one, the wording picks.
    const SIBLINGS: &[&str] = &["xp_date_change_declined"];

    fn highest_param(body: &str) -> usize {
        (1..=20)
            .filter(|n| body.contains(&format!("{{{{{n}}}}}")))
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn template_bodies_match_plan() {
        assert_eq!(
            ALL.len(),
            PLAN.len() + 1,
            "the plan's 17, xp_client_ready, the two of QC and xp_test"
        );
        for (t, (name, body)) in ALL.iter().zip(PLAN) {
            assert_eq!(t.name, *name);
            assert_eq!(t.body, *body, "{name}");
        }
        let names: BTreeSet<&str> = ALL.iter().map(|t| t.name).collect();
        assert_eq!(names.len(), ALL.len(), "names are unique");
        for t in ALL.iter().chain([&PROJECT_INVITATION]) {
            assert_eq!(
                t.params,
                highest_param(t.body),
                "{}: parameter count",
                t.name
            );
            // Every parameter 1..=n appears (Meta refuses gaps).
            for n in 1..=t.params {
                assert!(
                    t.body.contains(&format!("{{{{{n}}}}}")),
                    "{} lacks {{{{{n}}}}}",
                    t.name
                );
            }
            assert_eq!(t.samples.len(), t.params, "{}: samples", t.name);
            // Meta refuses bodies that start or end with a variable.
            assert!(
                !t.body.starts_with("{{"),
                "{} starts with a variable",
                t.name
            );
            assert!(
                !t.body.trim_end().ends_with("}}"),
                "{} ends with a variable",
                t.name
            );
            assert!(t.body.chars().count() <= 1024, "{}", t.name);
            assert!(!t.body.contains('\n'));
        }
    }

    /// The document the owner submits from says exactly what the code sends.
    #[test]
    fn the_submission_document_has_every_template() {
        let doc = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/operations/whatsapp-templates.md"
        ))
        .expect("the document");
        for t in ALL.iter().chain([&PROJECT_INVITATION]) {
            assert!(doc.contains(&format!("### `{}`", t.name)), "{}", t.name);
            assert!(doc.contains(t.body), "{}: the body differs", t.name);
        }
        assert!(doc.contains(BUTTON_URL) && doc.contains(INVITATION_BUTTON_URL));
        assert!(doc.contains(FOOTER));
    }

    #[test]
    fn every_whatsapp_event_has_a_template() {
        for k in EventKey::iter() {
            if let Some(name) = spec(k).whatsapp {
                assert!(get(name).is_some(), "{k:?}: {name}");
            }
        }
        // Every template is used by some event.
        for t in ALL {
            assert!(
                EventKey::iter().any(|k| spec(k).whatsapp == Some(t.name))
                    || SIBLINGS.contains(&t.name),
                "{} is unused",
                t.name
            );
        }
    }
}
