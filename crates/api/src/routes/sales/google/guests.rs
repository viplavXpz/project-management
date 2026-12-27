//! Who a meeting's invitation goes to, and what it is called (the owner, 27 Dec).
//!
//! A meeting keeps its addresses in `app.sales_meetings.attendees` (a JSON list), in this order:
//! the client first (always invited), then the sales colleagues, then any extra guests the rep
//! typed. A list read back is split the same way: the first address is the client's unless it is
//! a colleague's (a booking from before the client was always invited), the colleagues are the
//! addresses of sales reps, and every other address is an extra guest.

use domain::sales::crm::record::clean_email;

/// At most this many extra guests on one meeting (Google's own limit is far higher; outside
/// guests count towards a rep's Calendar usage limits).
pub const EXTRA_MAX: usize = 20;

/// The invitation's title: `Xplorazzi - {Company} | {KDM name} ({Designation})`. The KDM is the
/// lead and the designation their job title. Without a designation the brackets go; without a
/// company, `Xplorazzi - {KDM name} ({Designation})`. Runs of spaces become one, and an empty part
/// leaves no separator behind.
pub fn invite_title(company: Option<&str>, kdm: &str, designation: Option<&str>) -> String {
    let tidy = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let company = company.map(tidy).filter(|c| !c.is_empty());
    let name = tidy(kdm);
    let who = match designation.map(tidy).filter(|d| !d.is_empty()) {
        Some(d) if name.is_empty() => format!("({d})"),
        Some(d) => format!("{name} ({d})"),
        None => name,
    };
    match (company, who.is_empty()) {
        (Some(c), false) => format!("Xplorazzi - {c} | {who}"),
        (Some(c), true) => format!("Xplorazzi - {c}"),
        (None, false) => format!("Xplorazzi - {who}"),
        (None, true) => "Xplorazzi".to_string(),
    }
}

/// A meeting's addresses, by who they are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Invited {
    /// The client's address (none on a booking from before the client was always invited).
    pub client: Option<String>,
    /// Sales colleagues' addresses.
    pub team: Vec<String>,
    /// Extra guests the rep added by address.
    pub extras: Vec<String>,
}

impl Invited {
    /// Read a kept list: the first address is the client's unless `is_rep` says it is a
    /// colleague's; the other colleagues' addresses are the team; anything else is an extra guest.
    pub fn split(attendees: &[String], is_rep: impl Fn(&str) -> bool) -> Invited {
        let mut out = Invited::default();
        for (i, a) in attendees.iter().enumerate() {
            if is_rep(a) {
                out.team.push(a.clone());
            } else if i == 0 {
                out.client = Some(a.clone());
            } else {
                out.extras.push(a.clone());
            }
        }
        out
    }

    /// The addresses to send to Google and keep: the client, the colleagues, the extra guests;
    /// each once (whatever its case), and never one of the organizer's own.
    pub fn addresses(&self, organizer: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let all = self
            .client
            .iter()
            .chain(self.team.iter())
            .chain(self.extras.iter());
        for a in all {
            let a = a.trim();
            if a.is_empty()
                || organizer.iter().any(|o| o.eq_ignore_ascii_case(a))
                || out.iter().any(|x| x.eq_ignore_ascii_case(a))
            {
                continue;
            }
            out.push(a.to_string());
        }
        out
    }
}

/// Why a list of extra guests was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestError {
    /// One of them is not an address (`422 invalid_guest`).
    Invalid,
    /// More than [`EXTRA_MAX`] (`422 too_many_guests`).
    TooMany,
}

impl GuestError {
    pub fn code(self) -> &'static str {
        match self {
            GuestError::Invalid => "invalid_guest",
            GuestError::TooMany => "too_many_guests",
        }
    }
}

/// Extra guests as typed: each checked as the lead's email is, lower-cased, blanks dropped, each
/// once whatever its case; at most [`EXTRA_MAX`]. The organizer and anyone already invited are
/// taken out later ([`Invited::addresses`]).
pub fn clean_extras(raw: &[String]) -> Result<Vec<String>, GuestError> {
    // A body far over the limit is refused before any address is read.
    if raw.len() > EXTRA_MAX * 5 {
        return Err(GuestError::TooMany);
    }
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        match clean_email(r) {
            Ok(None) => {}
            Ok(Some(e)) => {
                if !out.contains(&e) {
                    out.push(e);
                }
            }
            Err(_) => return Err(GuestError::Invalid),
        }
    }
    if out.len() > EXTRA_MAX {
        return Err(GuestError::TooMany);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_title_names_the_company_the_kdm_and_their_designation() {
        assert_eq!(
            invite_title(Some("Brightleaf"), "Anita Rao", Some("Head of Marketing")),
            "Xplorazzi - Brightleaf | Anita Rao (Head of Marketing)"
        );
    }

    #[test]
    fn the_title_drops_an_empty_designation_and_its_brackets() {
        for d in [None, Some(""), Some("   ")] {
            assert_eq!(
                invite_title(Some("Brightleaf"), "Anita Rao", d),
                "Xplorazzi - Brightleaf | Anita Rao",
                "{d:?}"
            );
        }
    }

    #[test]
    fn the_title_without_a_company_starts_with_the_kdm() {
        for c in [None, Some(""), Some("  ")] {
            assert_eq!(
                invite_title(c, "Anita Rao", Some("CMO")),
                "Xplorazzi - Anita Rao (CMO)",
                "{c:?}"
            );
            assert_eq!(invite_title(c, "Anita Rao", None), "Xplorazzi - Anita Rao");
        }
    }

    #[test]
    fn the_title_has_no_double_spaces_or_empty_parts() {
        assert_eq!(
            invite_title(
                Some("  Bright   Leaf "),
                "  Anita   Rao ",
                Some(" Head  of   Sales ")
            ),
            "Xplorazzi - Bright Leaf | Anita Rao (Head of Sales)"
        );
        assert_eq!(
            invite_title(Some("Brightleaf"), " ", Some("CMO")),
            "Xplorazzi - Brightleaf | (CMO)"
        );
        assert_eq!(
            invite_title(Some("Brightleaf"), "", None),
            "Xplorazzi - Brightleaf"
        );
        assert_eq!(invite_title(None, "", None), "Xplorazzi");
        for t in [
            invite_title(Some("A"), "B", Some("C")),
            invite_title(None, " B ", Some(" ")),
        ] {
            assert!(!t.contains("  ") && !t.contains("()"), "{t}");
            assert!(t.starts_with("Xplorazzi - "), "{t}");
        }
    }

    #[test]
    fn a_kept_list_splits_into_client_team_and_extras() {
        let reps = ["rina@xperie.nz", "dev@xperie.nz"];
        let is_rep = |a: &str| reps.iter().any(|r| r.eq_ignore_ascii_case(a));
        assert_eq!(
            Invited::split(
                &s(&["anita@x.example", "Rina@xperie.nz", "cfo@x.example"]),
                is_rep
            ),
            Invited {
                client: Some("anita@x.example".into()),
                team: s(&["Rina@xperie.nz"]),
                extras: s(&["cfo@x.example"]),
            }
        );
        // A booking from before the client was always invited: a colleague first, no client.
        assert_eq!(
            Invited::split(&s(&["rina@xperie.nz", "cfo@x.example"]), is_rep),
            Invited {
                client: None,
                team: s(&["rina@xperie.nz"]),
                extras: s(&["cfo@x.example"]),
            }
        );
        assert_eq!(Invited::split(&[], is_rep), Invited::default());
    }

    #[test]
    fn the_addresses_go_client_first_each_once_never_the_organizer() {
        let inv = Invited {
            client: Some("anita@x.example".into()),
            team: s(&["rina@xperie.nz", "ravi@xperie.nz"]),
            extras: s(&["ANITA@x.example", "cfo@x.example", "Rina@xperie.nz", " "]),
        };
        assert_eq!(
            inv.addresses(&s(&["Ravi@xperie.nz"])),
            s(&["anita@x.example", "rina@xperie.nz", "cfo@x.example"])
        );
    }

    #[test]
    fn extra_guests_are_checked_lowered_and_deduped() {
        assert_eq!(
            clean_extras(&s(&[
                " CFO@X.example ",
                "",
                "cfo@x.example",
                "ops@x.example"
            ])),
            Ok(s(&["cfo@x.example", "ops@x.example"]))
        );
        assert_eq!(
            clean_extras(&s(&["not an address"])),
            Err(GuestError::Invalid)
        );
        assert_eq!(clean_extras(&s(&["a@b"])), Err(GuestError::Invalid));
        assert_eq!(GuestError::Invalid.code(), "invalid_guest");
    }

    #[test]
    fn extra_guests_stop_at_twenty() {
        let twenty: Vec<String> = (0..EXTRA_MAX).map(|i| format!("g{i}@x.example")).collect();
        assert_eq!(clean_extras(&twenty).map(|v| v.len()), Ok(EXTRA_MAX));
        // The same address twice counts once.
        let mut again = twenty.clone();
        again.push("G0@x.example".into());
        assert_eq!(clean_extras(&again).map(|v| v.len()), Ok(EXTRA_MAX));
        let mut over = twenty;
        over.push("one-more@x.example".into());
        assert_eq!(clean_extras(&over), Err(GuestError::TooMany));
        assert_eq!(GuestError::TooMany.code(), "too_many_guests");
    }
}
