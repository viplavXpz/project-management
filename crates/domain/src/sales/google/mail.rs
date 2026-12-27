//! Which mail in a rep's mailbox the CRM keeps, and bounces.
//!
//! **Only mail to or from a known sales person's address is stored** (design §8.5): the rest of
//! the mailbox is skipped without being written or logged.
//!
//! Round 4 (6.3): a "delayed delivery" notice is not a bounce ([`is_delay`]), and a bounce only
//! counts when it refers to a message the portal has with that lead (the mailbox check matches
//! [`Mail::references`] and the Gmail thread against what it stored): a mail from
//! `postmaster@` anywhere naming the lead's address is not enough.

use std::collections::HashSet;

/// What the rules look at in one message. Addresses are compared in lower case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mail {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body_text: String,
    /// `X-Failed-Recipients`.
    pub failed_recipients: Vec<String>,
    /// A delivery report (`multipart/report`).
    pub is_report: bool,
    /// The Message-IDs this mail refers to (`In-Reply-To`, `References`, and a delivery report's
    /// copy of the original message's `Message-ID`), as `<id>`.
    pub references: Vec<String>,
    /// The text of a delivery report's `message/delivery-status` part (its `Action:` and
    /// `Status:` lines); empty when there is none.
    pub delivery_status: String,
}

/// Who wrote a kept message, seen from the rep's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// From a known person.
    In,
    /// From the rep (or a colleague) to a known person.
    Out,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::In => "in",
            Direction::Out => "out",
        }
    }
}

/// A kept message: its direction and the known addresses it involves (sender first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relevant {
    pub direction: Direction,
    pub people: Vec<String>,
}

/// Lower case, trimmed.
pub fn normalise(addr: &str) -> String {
    addr.trim().to_lowercase()
}

/// Keep `mail` only when a known address is its sender or one of its recipients. A message only
/// between the rep and colleagues is `None`.
pub fn relevant(mail: &Mail, known: &HashSet<String>) -> Option<Relevant> {
    let from = normalise(&mail.from);
    let mut people: Vec<String> = Vec::new();
    for a in std::iter::once(&mail.from).chain(&mail.to).chain(&mail.cc) {
        let a = normalise(a);
        if known.contains(&a) && !people.contains(&a) {
            people.push(a);
        }
    }
    if people.is_empty() {
        return None;
    }
    let direction = if known.contains(&from) {
        Direction::In
    } else {
        Direction::Out
    };
    Some(Relevant { direction, people })
}

fn is_mailer(from: &str) -> bool {
    let local = from.split('@').next().unwrap_or_default();
    matches!(local, "mailer-daemon" | "postmaster" | "mail-daemon")
}

fn looks_like_failure(subject: &str) -> bool {
    let s = subject.to_lowercase();
    [
        "delivery status notification",
        "undeliverable",
        "undelivered mail",
        "delivery failure",
        "mail delivery failed",
        "returned mail",
        "failure notice",
        "delivery has failed",
        "address not found",
    ]
    .iter()
    .any(|p| s.contains(p))
}

/// Email-looking words of `text`, lower case, in order.
fn addresses_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "<>()[],;:\"'".contains(c))
        .map(|w| w.trim_matches(|c: char| c == '.' || c == '*'))
        .filter(|w| {
            let mut parts = w.split('@');
            matches!((parts.next(), parts.next(), parts.next()),
                (Some(l), Some(d), None) if !l.is_empty() && d.contains('.') && !d.ends_with('.'))
        })
        .map(str::to_lowercase)
        .collect()
}

/// A notice that delivery is only late and will be tried again (Gmail's "Delivery Status
/// Notification (Delay)": "will retry for 46 more hours"): not a bounce (round 4, 6.3). Its
/// subject says so, or its delivery report's action is `delayed`, or (with no `Action:` line at
/// all) every status it gives is a temporary `4.x.x`. Any `Action: failed` is never a delay:
/// the server gave up, even with a temporary code such as `4.4.7` (round 5, 3.5).
pub fn is_delay(mail: &Mail) -> bool {
    let field = |name: &str| -> Vec<String> {
        mail.delivery_status
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| v.trim().to_lowercase())
            })
            .collect()
    };
    let actions = field("Action");
    if actions.iter().any(|a| a == "failed") {
        return false;
    }
    let subject = mail.subject.to_lowercase();
    if ["(delay)", "delayed", "not delivered yet", "will retry"]
        .iter()
        .any(|p| subject.contains(p))
    {
        return true;
    }
    if actions.iter().any(|a| a == "delayed") {
        return true;
    }
    let statuses = field("Status");
    actions.is_empty() && !statuses.is_empty() && statuses.iter().all(|s| s.starts_with("4."))
}

/// The Message-IDs (`<local@domain>`) in a header value or header text, in order, once each.
pub fn message_ids(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find('<') {
        let Some(b) = rest[a..].find('>') else {
            break;
        };
        let id = rest[a + 1..a + b].trim();
        if id.contains('@') && !id.contains(char::is_whitespace) && !id.contains('<') {
            let id = format!("<{id}>");
            if !out.contains(&id) {
                out.push(id);
            }
        }
        rest = &rest[a + b + 1..];
    }
    out
}

/// A bounce: the address that could not be reached. A mailer-daemon or postmaster message, or a
/// delivery report with a failure subject; the address is `X-Failed-Recipients`, else the first
/// address in the text that is not the mailer's own. A normal reply, and a notice that delivery
/// is only delayed ([`is_delay`]), are `None`. Whether it refers to a message the portal sent is
/// the mailbox check's to decide (round 4, 6.3).
pub fn is_bounce(mail: &Mail) -> Option<String> {
    let from = normalise(&mail.from);
    if is_delay(mail) {
        return None;
    }
    let bounce = is_mailer(&from) || (mail.is_report && looks_like_failure(&mail.subject));
    if !bounce || !(looks_like_failure(&mail.subject) || !mail.failed_recipients.is_empty()) {
        return None;
    }
    if let Some(a) = mail.failed_recipients.first() {
        return Some(normalise(a));
    }
    let own: Vec<String> = mail.to.iter().map(|a| normalise(a)).collect();
    addresses_in(&mail.body_text)
        .into_iter()
        .find(|a| *a != from && !own.contains(a) && !is_mailer(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> HashSet<String> {
        ["anita@brightleaf.example".to_string()].into()
    }

    fn mail(from: &str, to: &[&str], cc: &[&str]) -> Mail {
        Mail {
            from: from.into(),
            to: to.iter().map(|s| s.to_string()).collect(),
            cc: cc.iter().map(|s| s.to_string()).collect(),
            ..Mail::default()
        }
    }

    #[test]
    fn relevant_when_the_lead_is_in_to() {
        let r = relevant(
            &mail("asha@xperie.nz", &["Anita@Brightleaf.example"], &[]),
            &known(),
        )
        .unwrap();
        assert_eq!(r.direction, Direction::Out);
        assert_eq!(r.people, vec!["anita@brightleaf.example"]);
    }

    #[test]
    fn relevant_when_the_lead_is_in_from() {
        let r = relevant(
            &mail(
                "anita@brightleaf.example",
                &["asha@xperie.nz"],
                &["ravi@xperie.nz"],
            ),
            &known(),
        )
        .unwrap();
        assert_eq!(r.direction, Direction::In);
    }

    #[test]
    fn only_a_colleague_is_not_relevant() {
        assert_eq!(
            relevant(
                &mail("ravi@xperie.nz", &["asha@xperie.nz"], &["boss@xperie.nz"]),
                &known()
            ),
            None
        );
    }

    #[test]
    fn a_mailer_daemon_bounce_names_the_address() {
        let m = Mail {
            from: "mailer-daemon@googlemail.com".into(),
            to: vec!["asha@xperie.nz".into()],
            subject: "Delivery Status Notification (Failure)".into(),
            body_text: "Address not found\n\nYour message wasn't delivered to \
                        anita@brightleaf.example because the address couldn't be found."
                .into(),
            ..Mail::default()
        };
        assert_eq!(is_bounce(&m).as_deref(), Some("anita@brightleaf.example"));
    }

    #[test]
    fn failed_recipients_header_wins() {
        let m = Mail {
            from: "MAILER-DAEMON@mx.example".into(),
            subject: "Undelivered Mail Returned to Sender".into(),
            failed_recipients: vec!["Bob@X.io".into()],
            body_text: "something about other@y.io".into(),
            ..Mail::default()
        };
        assert_eq!(is_bounce(&m).as_deref(), Some("bob@x.io"));
    }

    /// Round 4 (6.3): Gmail's own "the delivery is late" notice is no bounce, by its subject or
    /// by its delivery report alone.
    #[test]
    fn a_delay_notice_is_not_a_bounce() {
        let gmail_delay = Mail {
            from: "mailer-daemon@googlemail.com".into(),
            to: vec!["asha@xperie.nz".into()],
            subject: "Delivery Status Notification (Delay)".into(),
            body_text: "Message not delivered yet. There was a temporary problem delivering your \
                        message to anita@brightleaf.example. Gmail will retry for 46 more hours."
                .into(),
            is_report: true,
            delivery_status: "Final-Recipient: rfc822; anita@brightleaf.example\n\
                              Action: delayed\nStatus: 4.4.1\n"
                .into(),
            ..Mail::default()
        };
        assert!(is_delay(&gmail_delay));
        assert_eq!(is_bounce(&gmail_delay), None);
        // The report alone says it: a temporary status, under a plain subject.
        let report_only = Mail {
            subject: "Undeliverable: Films for Brightleaf".into(),
            delivery_status: "Action: delayed\nStatus: 4.7.0".into(),
            ..gmail_delay.clone()
        };
        assert_eq!(is_bounce(&report_only), None);
        let temporary = Mail {
            delivery_status: "Status: 4.2.2".into(),
            ..report_only.clone()
        };
        assert_eq!(is_bounce(&temporary), None);
        // A failure for good still is one.
        let failed = Mail {
            subject: "Delivery Status Notification (Failure)".into(),
            delivery_status: "Action: failed\nStatus: 5.1.1".into(),
            failed_recipients: vec!["anita@brightleaf.example".into()],
            ..gmail_delay
        };
        assert!(!is_delay(&failed));
        assert_eq!(
            is_bounce(&failed).as_deref(),
            Some("anita@brightleaf.example")
        );
    }

    /// Round 5 (3.5): a server that gave up (`Action: failed`) with a temporary status code is a
    /// bounce, not a delay notice; a temporary code with another action line is not read alone.
    #[test]
    fn a_failed_action_with_a_temporary_code_is_a_bounce() {
        let gave_up = Mail {
            from: "postmaster@brightleaf.example".into(),
            to: vec!["asha@xperie.nz".into()],
            subject: "Undeliverable: Films for Brightleaf".into(),
            is_report: true,
            delivery_status: "Final-Recipient: rfc822; anita@brightleaf.example\n\
                              Action: failed\nStatus: 4.4.7\n"
                .into(),
            failed_recipients: vec!["anita@brightleaf.example".into()],
            ..Mail::default()
        };
        assert!(!is_delay(&gave_up));
        assert_eq!(
            is_bounce(&gave_up).as_deref(),
            Some("anita@brightleaf.example")
        );
        // Even under a subject that reads like a delay, a failed action is final.
        let odd = Mail {
            subject: "Delivery delayed".into(),
            ..gave_up.clone()
        };
        assert!(!is_delay(&odd));
        // A temporary status with an action other than failed or delayed is not a delay.
        let relayed = Mail {
            delivery_status: "Action: relayed\nStatus: 4.0.0".into(),
            ..gave_up
        };
        assert!(!is_delay(&relayed));
    }

    #[test]
    fn message_ids_are_read_from_headers() {
        assert_eq!(
            message_ids("<a1@mail.gmail.com> <b2@x.example>\r\n <a1@mail.gmail.com>"),
            vec!["<a1@mail.gmail.com>", "<b2@x.example>"]
        );
        assert_eq!(
            message_ids("Message-ID: < c3@y.example >"),
            vec!["<c3@y.example>"]
        );
        assert!(message_ids("no ids <here> or <a b@c>").is_empty());
    }

    #[test]
    fn a_normal_reply_is_not_a_bounce() {
        let m = Mail {
            from: "anita@brightleaf.example".into(),
            to: vec!["asha@xperie.nz".into()],
            subject: "Re: Delivery status of the film".into(),
            body_text: "Thanks, write to ravi@brightleaf.example too.".into(),
            ..Mail::default()
        };
        assert_eq!(is_bounce(&m), None);
    }
}
