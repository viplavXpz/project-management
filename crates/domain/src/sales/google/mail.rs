//! Which mail in a rep's mailbox the CRM keeps, and bounces.
//!
//! **Only mail to or from a known sales person's address is stored** (design §8.5): the rest of
//! the mailbox is skipped without being written or logged.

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

/// A bounce: the address that could not be reached. A mailer-daemon or postmaster message, or a
/// delivery report with a failure subject; the address is `X-Failed-Recipients`, else the first
/// address in the text that is not the mailer's own. A normal reply is `None`.
pub fn is_bounce(mail: &Mail) -> Option<String> {
    let from = normalise(&mail.from);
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
