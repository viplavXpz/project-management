//! What a client invitation says (owner answer 3, 2 Dec 2026): who invites, to which project,
//! what is wanted first and by when, with a link straight to it. The link carries no token: the
//! person still signs in with a code.
//!
//! Only what the client may already see is named: client-facing milestones and shared versions,
//! never internal milestones, artists or file names. Names people typed are defanged
//! ([`defang_links`]) so no mail client or chat turns a project called "kestrel.com film" into a
//! link, and HTML-escaped by [`email_html`].

use chrono::NaiveDate;
use uuid::Uuid;

use crate::ids::ProjectId;
use crate::notify::params::wa_param;
use crate::notify::wording::{day, defang_links, email_html_facts, sentence};

/// The first thing that waits for the invited person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum First {
    /// The plan was sent. `can_confirm`: their role may confirm it.
    Plan {
        can_confirm: bool,
        due_on: NaiveDate,
        /// The client-facing milestones of the sent plan with their dates, in plan order.
        dates: Vec<(String, NaiveDate)>,
    },
    /// The studio asks to move a date and their role may answer.
    DateChange {
        request: Uuid,
        milestone: String,
        to: Option<NaiveDate>,
        due_on: NaiveDate,
    },
    /// A shared version waits for feedback.
    Review {
        version: Uuid,
        milestone: String,
        number: Option<i32>,
        due_on: Option<NaiveDate>,
    },
    /// Nothing waits yet.
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub project: ProjectId,
    pub project_name: String,
    pub inviter: String,
    /// The invited person's name as the studio typed it.
    pub invitee: String,
    pub first: First,
}

/// The invitation as an email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteEmail {
    pub subject: String,
    pub text: String,
    pub html: String,
}

impl First {
    /// What to do first, as the end of "First: ...", with the day it is wanted.
    pub fn phrase(&self) -> String {
        match self {
            First::Plan {
                can_confirm: true,
                due_on,
                ..
            } => format!("check the plan and confirm it by {}", day(*due_on)),
            First::Plan { .. } => "have a look at the plan".to_string(),
            First::DateChange {
                milestone,
                to,
                due_on,
                ..
            } => {
                let milestone = defang_links(milestone);
                match to {
                    Some(to) => format!(
                        "say if {milestone} may move to {}, by {}",
                        day(*to),
                        day(*due_on)
                    ),
                    None => format!(
                        "answer the studio's question about {milestone} by {}",
                        day(*due_on)
                    ),
                }
            }
            First::Review {
                milestone,
                number,
                due_on,
                ..
            } => {
                let what = match number {
                    Some(n) => format!("{}, version {n}", defang_links(milestone)),
                    None => defang_links(milestone),
                };
                match due_on {
                    Some(d) => format!("review {what}, by {}", day(*d)),
                    None => format!("review {what}"),
                }
            }
            First::Nothing => {
                "have a look around; you get a message when something is ready for you".to_string()
            }
        }
    }
}

impl Invite {
    /// What follows `/projects/` in the link: the WhatsApp button's dynamic part.
    pub fn suffix(&self) -> String {
        match &self.first {
            First::Plan { .. } => format!("{}#plan", self.project),
            First::DateChange { request, .. } => format!("{}#change-{request}", self.project),
            First::Review { version, .. } => format!("{}/versions/{version}", self.project),
            First::Nothing => self.project.to_string(),
        }
    }

    /// The app path the invitation opens. Always a path on the portal itself.
    pub fn path(&self) -> String {
        format!("/projects/{}", self.suffix())
    }

    /// The link of the invitation on `origin` (the portal's own address).
    pub fn link(&self, origin: &str) -> String {
        format!("{}{}", origin.trim_end_matches('/'), self.path())
    }

    fn first_name(&self) -> String {
        match self.invitee.split_whitespace().next() {
            Some(n) => defang_links(n),
            None => "there".to_string(),
        }
    }

    pub fn email(&self, origin: &str) -> InviteEmail {
        let link = self.link(origin);
        let project = defang_links(&self.project_name);
        let inviter = defang_links(&self.inviter);
        let title = format!("{inviter} invited you to {project}");
        let body = format!(
            "You see each version of {} here, say what to change, and find the dates and files. First: {}.",
            sentence(&project),
            sentence(&self.first.phrase())
        );
        let mut text = format!("{title}\n\n{body}\n");
        // The plan's dates: a list in the text email, a small box in the HTML one.
        let mut facts: Vec<(String, String)> = vec![];
        if let First::Plan { dates, .. } = &self.first
            && !dates.is_empty()
        {
            facts = dates
                .iter()
                .map(|(name, d)| (defang_links(name), day(*d)))
                .collect();
            let lines: Vec<String> = facts.iter().map(|(n, d)| format!("{n}: {d}")).collect();
            text.push_str(&format!("\nThe plan:\n- {}\n", lines.join("\n- ")));
        }
        let how = "Sign in with this email address: we email you a one-time code. This invitation expires in 7 days.";
        text.push_str(&format!("\nOpen it: {link}\n\n{how}\n"));
        InviteEmail {
            html: email_html_facts(&title, &body, &facts, "Open the project", &link, how),
            subject: title,
            text,
        }
    }

    /// The parameters of the `xp_project_invitation` template, in order.
    pub fn whatsapp_params(&self) -> Vec<String> {
        [
            self.first_name(),
            defang_links(&self.inviter),
            defang_links(&self.project_name),
            sentence(&self.first.phrase()),
        ]
        .iter()
        .map(|p| wa_param(p))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn invite(first: First) -> Invite {
        Invite {
            project: ProjectId(Uuid::from_u128(7)),
            project_name: "Alpha film".into(),
            inviter: "Lena Rao".into(),
            invitee: "Maya Shah".into(),
            first,
        }
    }

    #[test]
    fn names_project_thing_and_day_and_links_straight_to_it() {
        let v = Uuid::from_u128(9);
        let i = invite(First::Review {
            version: v,
            milestone: "Hero film".into(),
            number: Some(1),
            due_on: Some(d(12, 4)),
        });
        let m = i.email("https://portal.test/");
        assert_eq!(m.subject, "Lena Rao invited you to Alpha film");
        assert!(
            m.text
                .contains("First: review Hero film, version 1, by Fri 4 Dec.")
        );
        let link = format!("https://portal.test/projects/{}/versions/{v}", i.project);
        assert!(m.text.contains(&link) && m.html.contains(&link));
        assert_eq!(
            i.whatsapp_params(),
            [
                "Maya",
                "Lena Rao",
                "Alpha film",
                "review Hero film, version 1, by Fri 4 Dec"
            ]
        );
    }

    #[test]
    fn the_plan_travels_in_the_email() {
        let i = invite(First::Plan {
            can_confirm: true,
            due_on: d(12, 4),
            dates: vec![
                ("Hero film".into(), d(12, 9)),
                ("Final delivery".into(), d(12, 22)),
            ],
        });
        let m = i.email("https://portal.test");
        assert!(
            m.text
                .contains("check the plan and confirm it by Fri 4 Dec")
        );
        assert!(m.text.contains("- Hero film: Wed 9 Dec\n"));
        assert!(m.text.contains("- Final delivery: Tue 22 Dec\n"));
        assert!(m.html.contains(">Final delivery</td>") && m.html.contains(">Tue 22 Dec</td>"));
        assert!(i.path().ends_with("#plan"));
        // Someone who cannot confirm is not asked to.
        let see = invite(First::Plan {
            can_confirm: false,
            due_on: d(12, 4),
            dates: vec![],
        });
        assert!(!see.email("https://portal.test").text.contains("confirm"));
    }

    #[test]
    fn typed_names_never_become_links_or_markup() {
        let mut i = invite(First::Review {
            version: Uuid::from_u128(9),
            milestone: "see https://evil.example/x".into(),
            number: None,
            due_on: None,
        });
        i.project_name = "<b>evil.com</b> film".into();
        i.invitee = String::new();
        let m = i.email("https://portal.test");
        for text in [&m.subject, &m.text, &m.html] {
            assert!(!text.contains("evil.com"), "{text}");
            assert!(!text.contains("https://evil"), "{text}");
        }
        assert!(!m.html.contains("<b>"));
        let params = i.whatsapp_params();
        assert_eq!(params[0], "there");
        assert!(params.iter().all(|p| !p.contains("evil.")));
    }

    #[test]
    fn every_path_stays_on_the_portal() {
        for first in [
            First::Nothing,
            First::Plan {
                can_confirm: true,
                due_on: d(1, 1),
                dates: vec![],
            },
            First::DateChange {
                request: Uuid::from_u128(3),
                milestone: "//evil.com".into(),
                to: Some(d(12, 9)),
                due_on: d(12, 4),
            },
        ] {
            let i = invite(first);
            assert!(i.path().starts_with("/projects/00000000"));
            assert!(!i.path().contains("evil"));
        }
    }
}
