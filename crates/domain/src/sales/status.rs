//! Sales statuses and the rules of design §6.2. The list itself is data
//! (`app.sales_statuses`, editable by the sales lead); the rules key off its flags.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Working,
    Meeting,
    Closed,
}

impl Lane {
    pub fn as_str(self) -> &'static str {
        match self {
            Lane::Working => "working",
            Lane::Meeting => "meeting",
            Lane::Closed => "closed",
        }
    }

    pub fn parse(s: &str) -> Option<Lane> {
        match s {
            "working" => Some(Lane::Working),
            "meeting" => Some(Lane::Meeting),
            "closed" => Some(Lane::Closed),
            _ => None,
        }
    }
}

/// What the next action on a lead is (CRM feedback, 14 Dec): it rides on the follow-up date.
/// No action on a follow-up reads as a call (every follow-up before it was one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FollowUpAction {
    Call,
    Email,
    #[serde(rename = "whatsapp")]
    WhatsApp,
}

impl FollowUpAction {
    pub fn as_str(self) -> &'static str {
        match self {
            FollowUpAction::Call => "call",
            FollowUpAction::Email => "email",
            FollowUpAction::WhatsApp => "whatsapp",
        }
    }

    pub fn parse(s: &str) -> Option<FollowUpAction> {
        match s {
            "call" => Some(FollowUpAction::Call),
            "email" => Some(FollowUpAction::Email),
            "whatsapp" => Some(FollowUpAction::WhatsApp),
            _ => None,
        }
    }

    /// "Call", "Email", "WhatsApp".
    pub fn label(self) -> &'static str {
        match self {
            FollowUpAction::Call => "Call",
            FollowUpAction::Email => "Email",
            FollowUpAction::WhatsApp => "WhatsApp",
        }
    }
}

/// The longest "waiting for" (a list value or the rep's own words).
pub const WAITING_FOR_MAX_CHARS: usize = 200;

/// A "waiting for" as sent: trimmed, blank is none, too long refused.
pub fn clean_waiting_for(raw: Option<&str>) -> Result<Option<String>, StatusError> {
    let Some(t) = raw.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if t.chars().count() > WAITING_FOR_MAX_CHARS || crate::text::has_hidden_or_control(t) {
        return Err(StatusError::WaitingForTooLong);
    }
    Ok(Some(t.to_string()))
}

/// One row of `app.sales_statuses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StatusDef {
    pub code: String,
    pub label: String,
    pub lane: Lane,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
    pub position: i32,
}

/// A status change asked for by a person (or by the tool for its few mechanical ones).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SetStatus {
    pub code: String,
    #[serde(default)]
    pub follow_up_on: Option<NaiveDate>,
    #[serde(default)]
    pub follow_up_time: Option<NaiveTime>,
    #[serde(default)]
    pub meeting_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub meeting_remarks: Option<String>,
    #[serde(default)]
    pub lost_reason: Option<String>,
    /// The next action with the follow-up (a status that needs one): Call when not sent.
    #[serde(default)]
    pub follow_up_action: Option<FollowUpAction>,
    /// What we are waiting for, with the follow-up: a value of the studio's list or the rep's
    /// own words, at most 200 characters.
    #[serde(default)]
    pub waiting_for: Option<String>,
    /// A status that needs no follow-up, on a lead with a next action: keep it (`true`) or remove
    /// it (`false`). Not sent: kept, except on a closed status, which removes it (the owner's
    /// rule, 14 Dec).
    #[serde(default)]
    pub keep_next_action: Option<bool>,
    /// The client's email, saved to the lead with this change (the outcome form's email box: Mail
    /// brochure and Meeting scheduled need one). Checked like an email
    /// edit; blank is none. Only a change of one lead uses it (never a bulk change).
    #[serde(default)]
    pub email: Option<String>,
    /// "Later today" on an outcome logged by hand (only `POST /api/sales/people/{id}/status`
    /// reads it): the code must be CB, and the server sets the call-back's day and time by the
    /// studio's setting, its hours and the rep's working days (sdr #5, round 3).
    #[serde(default)]
    pub later_today: bool,
    /// Sent by Log outcome (the outcome form; only `POST /api/sales/people/{id}/status` reads
    /// it): an answered outcome that keeps the status still answers the lead's waiting reply (B11,
    /// the owner, 25 Dec). The table's status cell and Set next action do not send it.
    #[serde(default)]
    pub log_outcome: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StatusError {
    /// No such status: removed since the form was opened (the plain sentence is
    /// [`messages::STATUS_GONE`]).
    #[error("status_gone")]
    UnknownStatus,
    #[error("follow_up_date_required")]
    FollowUpDateRequired,
    #[error("meeting_time_required")]
    MeetingTimeRequired,
    /// Company onboarded is reached by onboarding the company, not by a status change.
    #[error("onboard_instead")]
    OnboardInstead,
    /// "Waiting for" is over 200 characters.
    #[error("waiting_for_too_long")]
    WaitingForTooLong,
    /// Mail brochure or Meeting scheduled on a lead whose email is missing (no email, or it
    /// bounced): the sentence is [`super::email::EMAIL_REQUIRED`].
    #[error("email_required")]
    EmailRequired,
    /// The email sent with the change is not an email address.
    #[error("invalid_email")]
    InvalidEmail,
}

impl StatusError {
    /// The API error code.
    pub fn code(self) -> &'static str {
        match self {
            StatusError::UnknownStatus => "status_gone",
            StatusError::FollowUpDateRequired => "follow_up_date_required",
            StatusError::MeetingTimeRequired => "meeting_time_required",
            StatusError::OnboardInstead => "onboard_instead",
            StatusError::WaitingForTooLong => "waiting_for_too_long",
            StatusError::EmailRequired => "email_required",
            StatusError::InvalidEmail => "invalid_email",
        }
    }
}

/// The status onboarding sets (design §11).
pub const ONBOARDED: &str = "CO";

/// May a plain status change (the person page, the wrap-up card, closing parked leads) go from
/// `from` to `to`? Not to Company onboarded: only onboarding makes the client, the draft project
/// and the notice, and a plain change would skip all three (review finding P4). Saving CO again
/// for someone already at CO is fine: after onboarding from the wrap-up card, the card saves
/// the call at CO.
pub fn plain_change(from: &str, to: &str) -> Result<(), StatusError> {
    if to == ONBOARDED && from != ONBOARDED {
        Err(StatusError::OnboardInstead)
    } else {
        Ok(())
    }
}

/// The person's fields to write for a status change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusWrite {
    pub code: String,
    pub lane: Lane,
    /// Written as is (`None` clears).
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// Written only when `Some` (an earlier meeting stays on record otherwise).
    pub meeting_at: Option<DateTime<Utc>>,
    pub meeting_remarks: Option<String>,
    /// Written only when `Some`; cleared when the lane is not closed.
    pub lost_reason: Option<String>,
    /// Reset the retry state (tries 0, no retry date, not parked). True for every change except
    /// to a no-answer status ([`NO_ANSWER_STATUSES`]), which must keep counting attempts (§9.1).
    pub reset_retry: bool,
    /// The next action with the follow-up (`None` with no follow-up).
    pub follow_up_action: Option<FollowUpAction>,
    pub waiting_for: Option<String>,
    /// Leave the lead's follow-up, next action and waiting-for as they are (a status that needs
    /// no follow-up, the next action kept). The four fields above are then not written.
    pub keep_follow_up: bool,
}

/// The code the tool sets after an unanswered call.
pub const NO_RESPONSE: &str = "NR";

/// The statuses that say "the call was not answered": NR (no response) and NC (not
/// contactable). A call recorded for one of them set by hand is a try (the owner, 22 Dec).
pub const NO_ANSWER_STATUSES: [&str; 2] = [NO_RESPONSE, "NC"];

/// Is `code` one of [`NO_ANSWER_STATUSES`]?
pub fn is_no_answer(code: &str) -> bool {
    NO_ANSWER_STATUSES.contains(&code)
}

/// Rules of design §6.2: a follow-up date is kept only when `needs_follow_up` (and is then
/// required); a meeting-lane status needs `meeting_at`; a closed lane clears follow-up and retry.
/// An open no-answer status (NR) keeps a date when one is sent (B9, the owner, 25 Dec: a lead
/// nobody has reached stays at No response with the day the rep will try again).
pub fn apply_status(def: &StatusDef, req: &SetStatus) -> Result<StatusWrite, StatusError> {
    if def.code != req.code {
        return Err(StatusError::UnknownStatus);
    }
    let closed = def.lane == Lane::Closed;
    let waiting_for = clean_waiting_for(req.waiting_for.as_deref())?;
    let dated_miss = !closed && is_no_answer(&def.code) && req.follow_up_on.is_some();
    // The next action (the owner's rule, 14 Dec): a status that needs a follow-up sets it; one
    // that needs none keeps the lead's by default, a closed one removes it by default.
    let (follow_up_on, follow_up_time, follow_up_action, waiting_for, keep_follow_up) =
        if (def.needs_follow_up && !closed) || dated_miss {
            let Some(day) = req.follow_up_on else {
                return Err(StatusError::FollowUpDateRequired);
            };
            (
                Some(day),
                req.follow_up_time,
                Some(req.follow_up_action.unwrap_or(FollowUpAction::Call)),
                waiting_for,
                false,
            )
        } else {
            let keep = req.keep_next_action.unwrap_or(!closed);
            (None, None, None, None, keep)
        };
    if def.lane == Lane::Meeting && req.meeting_at.is_none() {
        return Err(StatusError::MeetingTimeRequired);
    }
    Ok(StatusWrite {
        code: def.code.clone(),
        lane: def.lane,
        follow_up_on,
        follow_up_time,
        follow_up_action,
        waiting_for,
        keep_follow_up,
        meeting_at: req.meeting_at,
        meeting_remarks: req
            .meeting_remarks
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        lost_reason: if closed {
            req.lost_reason
                .as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            None
        },
        reset_retry: closed || !is_no_answer(&def.code),
    })
}

/// May the tool set NR after an unanswered call? Only when the person is not further along:
/// at UNKNOWN, NR or FU. Not NC: it is closed (the owner, 23 Dec), and NR would reopen it.
pub fn may_auto_no_response(current: &str) -> bool {
    matches!(current, "UNKNOWN" | "NR" | "FU")
}

/// "Call back on…" after an unanswered call to a lead nobody has reached (UNKNOWN, FU, NR): the
/// lead stays at No response with that day (B9, the owner, 25 Dec), so its try counts and it still
/// parks when its tries run out; a lead someone has reached keeps the call-back. `None` when the
/// request stands as sent.
pub fn missed_call_back(before: &str, connected: bool, req: &SetStatus) -> Option<SetStatus> {
    (!connected && may_auto_no_response(before) && req.code == "CB" && req.follow_up_on.is_some())
        .then(|| SetStatus {
            code: NO_RESPONSE.into(),
            ..req.clone()
        })
}

/// The untouched statuses (sdr #1, the owner, 23 Dec): a lead nobody has qualified yet, or one
/// that never answers. Only these count tries toward parking, and only these are parked and moved
/// to another rep. A lead a person qualified (CB, MB, MS, FP, DC, CO or any other status) stays
/// with its rep however many calls go unanswered: the calls are recorded, the tries are not.
pub const COUNTS_TRIES: [&str; 4] = ["UNKNOWN", "FU", "NR", "NC"];

/// Does an unanswered call to a lead at `status` count as a try (and can its tries park it)?
pub fn counts_tries(status: &str) -> bool {
    COUNTS_TRIES.contains(&status)
}

/// The nine statuses the tool sets itself or keys a feature off (the fresh list: UNKNOWN, FU;
/// no answer: NR; imports: RE, NNF; meetings: MS; the closer and "Discovery calls done": DC;
/// onboarding: CO; "Later today" and its L key: CB): renamed, re-coded and hidden, never removed, their lane fixed. Everything
/// stored names them by key, so a re-code never turns a feature off.
pub const SYSTEM_STATUSES: [&str; 9] = ["UNKNOWN", "NR", "RE", "NNF", "MS", "CO", "DC", "FU", "CB"];

/// Is `key` one of the nine the tool relies on?
pub fn is_system(key: &str) -> bool {
    SYSTEM_STATUSES.contains(&key)
}

/// Statuses set for one person at a time, never by moving people in bulk (a status removal):
/// a meeting needs its time, a discovery call and a meeting count in Numbers and on the board,
/// and Company onboarded is reached by onboarding only.
pub const SET_ONE_BY_ONE: [&str; 3] = ["MS", "DC", "CO"];

/// Is `key` one a removal may not move people to?
pub fn set_one_by_one(key: &str) -> bool {
    SET_ONE_BY_ONE.contains(&key)
}

/// The longest shown code.
pub const SHORT_CODE_MAX: usize = 12;

/// A shown code: 1 to 12 of A to Z, 0 to 9 and `_`.
pub fn valid_short_code(code: &str) -> bool {
    (1..=SHORT_CODE_MAX).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// A shown code as typed: trimmed and in capitals (the rule is then [`valid_short_code`]).
pub fn clean_short_code(raw: &str) -> String {
    raw.trim().to_ascii_uppercase()
}

/// The code suggested for a new status named `name` (the web's `suggestCode`): the initials of
/// its words, at most four ("Hot prospect" -> `HP`); one word gives its first four letters. If
/// taken (any case), a digit is added: `HP2`, `HP3`… Empty for a name with nothing to use.
pub fn suggest_code(name: &str, taken: &[&str]) -> String {
    let upper = name.to_ascii_uppercase();
    let words: Vec<&str> = upper
        .split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .collect();
    let base: String = match words.as_slice() {
        [] => return String::new(),
        [one] => one.chars().take(4).collect(),
        many => many
            .iter()
            .filter_map(|w| w.chars().next())
            .take(4)
            .collect(),
    };
    let used = |c: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(c));
    if !used(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}{n}"))
        .find(|c| !used(c))
        .unwrap_or(base)
}

/// The key of a new status whose shown code is `short_code`: the code itself when free, else
/// the code and a digit (`HP2`, `HP3`…) until free. Keys start with a letter, so a code that
/// does not gets an `S` in front. `taken` says whether a key is in use (or was).
pub fn key_for(short_code: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if short_code.starts_with(|c: char| c.is_ascii_uppercase()) {
        short_code.to_string()
    } else {
        format!("S{short_code}")
    };
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|n| format!("{base}{n}"))
        .find(|c| !taken(c))
        .unwrap_or(base)
}

/// The plain sentences of the status settings and of a save on a removed status.
pub mod messages {
    pub const INVALID_CODE: &str = "Use 1 to 12 of A to Z, 0 to 9 and _.";
    pub const CODE_TAKEN: &str = "Another status already has that code.";
    pub const INVALID_STATUS: &str = "Give the status a name of up to 40 characters.";
    pub const TOO_MANY_QUICK: &str = "Six quick buttons at most. Turn one off first.";
    pub const LANE_FIXED: &str = "The tool sets this status itself. Its stage stays.";
    pub const SYSTEM_STATUS: &str = "The tool sets this status itself. Hide it instead.";
    pub const INVALID_MOVE_TO: &str = "Pick another status that is not hidden. People are not moved to a meeting, a discovery call or onboarded this way.";
    pub const STATUS_GONE: &str = "That status was removed. Pick another.";
    pub const MEETING_LANE_HAS_PEOPLE: &str =
        "People on this status would have no meeting time. Move them one at a time.";

    /// Removing a status people are on.
    pub fn move_to_required(people: i64) -> String {
        if people == 1 {
            "Pick a status to move its 1 person to.".to_string()
        } else {
            format!("Pick a status to move its {people} people to.")
        }
    }
}

/// What a status key that no longer exists reads as (never the raw key).
pub const REMOVED_LABEL: &str = "a removed status";

/// A status as people see it: its shown code and its name, by key (`app.sales_statuses.code`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusNames {
    names: std::collections::HashMap<String, (String, String)>,
}

impl StatusNames {
    /// From (key, shown code, name) triples.
    pub fn new(rows: impl IntoIterator<Item = (String, String, String)>) -> Self {
        StatusNames {
            names: rows
                .into_iter()
                .map(|(key, code, label)| (key, (code, label)))
                .collect(),
        }
    }

    /// The shown code of `key`; the key itself when the status is gone.
    pub fn code(&self, key: &str) -> String {
        self.names
            .get(key)
            .map_or_else(|| key.to_string(), |(c, _)| c.clone())
    }

    /// The name of `key`; [`REMOVED_LABEL`] when the status is gone.
    pub fn label(&self, key: &str) -> String {
        self.names
            .get(key)
            .map_or_else(|| REMOVED_LABEL.to_string(), |(_, l)| l.clone())
    }

    /// Is `key` a status of the studio?
    pub fn has(&self, key: &str) -> bool {
        self.names.contains_key(key)
    }

    /// The key a person typed or a file wrote means: a shown code first, then a key, then a
    /// name, any letter case. `None` when it names no status.
    pub fn key_of(&self, typed: &str) -> Option<String> {
        let t = typed.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            return None;
        }
        let pick = |f: &dyn Fn(&str, &(String, String)) -> bool| {
            let mut hits: Vec<&String> = self
                .names
                .iter()
                .filter(|(k, v)| f(k, v))
                .map(|(k, _)| k)
                .collect();
            hits.sort();
            hits.first().map(|k| (*k).clone())
        };
        pick(&|_, (code, _)| code.eq_ignore_ascii_case(&t))
            .or_else(|| pick(&|k, _| k.eq_ignore_ascii_case(&t)))
            .or_else(|| pick(&|_, (_, label)| label.eq_ignore_ascii_case(&t)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(code: &str, lane: Lane, needs_follow_up: bool) -> StatusDef {
        StatusDef {
            code: code.into(),
            label: code.into(),
            lane,
            needs_follow_up,
            quick_button: false,
            hidden: false,
            position: 0,
        }
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn no_response_keeps_a_date_when_one_is_sent_and_needs_none() {
        let nr = def("NR", Lane::Working, false);
        let dated = SetStatus {
            code: "NR".into(),
            follow_up_on: Some(day(8)),
            follow_up_time: Some(NaiveTime::from_hms_opt(16, 0, 0).unwrap()),
            ..Default::default()
        };
        let w = apply_status(&nr, &dated).unwrap();
        assert_eq!(w.follow_up_on, Some(day(8)));
        assert_eq!(w.follow_up_time, NaiveTime::from_hms_opt(16, 0, 0));
        assert_eq!(w.follow_up_action, Some(FollowUpAction::Call));
        assert!(!w.keep_follow_up && !w.reset_retry);
        // Without a date it is the plain No response, keeping the next action.
        let plain = SetStatus {
            code: "NR".into(),
            ..Default::default()
        };
        let w = apply_status(&nr, &plain).unwrap();
        assert_eq!(w.follow_up_on, None);
        assert!(w.keep_follow_up);
        // A closed no-answer status (Not contactable) never keeps one.
        let nc = SetStatus {
            code: "NC".into(),
            follow_up_on: Some(day(8)),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&def("NC", Lane::Closed, false), &nc)
                .unwrap()
                .follow_up_on,
            None
        );
    }

    #[test]
    fn call_back_after_a_miss_keeps_a_lead_nobody_reached_at_no_response() {
        let cb = SetStatus {
            code: "CB".into(),
            follow_up_on: Some(day(8)),
            follow_up_time: NaiveTime::from_hms_opt(11, 0, 0),
            ..Default::default()
        };
        for before in ["UNKNOWN", "FU", "NR"] {
            let kept = missed_call_back(before, false, &cb).expect(before);
            assert_eq!(kept.code, "NR", "{before}");
            assert_eq!(
                (kept.follow_up_on, kept.follow_up_time),
                (cb.follow_up_on, cb.follow_up_time)
            );
        }
        // Someone reached the lead, or the call was answered, or it is closed: as sent.
        assert_eq!(missed_call_back("DC", false, &cb), None);
        assert_eq!(missed_call_back("CB", false, &cb), None);
        assert_eq!(missed_call_back("NC", false, &cb), None);
        assert_eq!(missed_call_back("FU", true, &cb), None);
        // Another status after a miss is not a call-back.
        let mb = SetStatus {
            code: "MB".into(),
            ..cb.clone()
        };
        assert_eq!(missed_call_back("FU", false, &mb), None);
    }

    #[test]
    fn a_follow_up_status_sets_the_action_call_by_default() {
        let req = SetStatus {
            code: "CB".into(),
            follow_up_on: Some(day(10)),
            ..Default::default()
        };
        let w = apply_status(&def("CB", Lane::Working, true), &req).unwrap();
        assert_eq!(w.follow_up_action, Some(FollowUpAction::Call));
        assert!(!w.keep_follow_up);
        let req = SetStatus {
            follow_up_action: Some(FollowUpAction::Email),
            waiting_for: Some(" A reply to my email ".into()),
            ..req
        };
        let w = apply_status(&def("CB", Lane::Working, true), &req).unwrap();
        assert_eq!(w.follow_up_action, Some(FollowUpAction::Email));
        assert_eq!(w.waiting_for.as_deref(), Some("A reply to my email"));
    }

    #[test]
    fn a_status_without_follow_up_keeps_the_next_action_by_default() {
        let req = SetStatus {
            code: "DC".into(),
            ..Default::default()
        };
        let w = apply_status(&def("DC", Lane::Working, false), &req).unwrap();
        assert!(w.keep_follow_up);
    }

    #[test]
    fn remove_it_clears_the_next_action() {
        let req = SetStatus {
            code: "DC".into(),
            keep_next_action: Some(false),
            ..Default::default()
        };
        let w = apply_status(&def("DC", Lane::Working, false), &req).unwrap();
        assert!(!w.keep_follow_up);
        assert_eq!(
            (w.follow_up_on, w.follow_up_action, w.waiting_for),
            (None, None, None)
        );
    }

    #[test]
    fn a_closed_status_removes_the_next_action_by_default_and_can_keep_it() {
        let req = SetStatus {
            code: "NI".into(),
            ..Default::default()
        };
        assert!(
            !apply_status(&def("NI", Lane::Closed, false), &req)
                .unwrap()
                .keep_follow_up
        );
        let req = SetStatus {
            keep_next_action: Some(true),
            ..req
        };
        assert!(
            apply_status(&def("NI", Lane::Closed, false), &req)
                .unwrap()
                .keep_follow_up
        );
    }

    #[test]
    fn waiting_for_over_200_characters_is_refused() {
        let req = |w: String| SetStatus {
            code: "CB".into(),
            follow_up_on: Some(day(10)),
            waiting_for: Some(w),
            ..Default::default()
        };
        let cb = def("CB", Lane::Working, true);
        assert_eq!(
            apply_status(&cb, &req("x".repeat(201))),
            Err(StatusError::WaitingForTooLong)
        );
        assert!(apply_status(&cb, &req("x".repeat(200))).is_ok());
        assert_eq!(
            apply_status(&cb, &req("  ".into())).unwrap().waiting_for,
            None
        );
    }

    #[test]
    fn follow_up_kept_only_for_follow_up_statuses() {
        let req = SetStatus {
            code: "CB".into(),
            follow_up_on: Some(day(10)),
            follow_up_time: NaiveTime::from_hms_opt(15, 30, 0),
            ..Default::default()
        };
        let w = apply_status(&def("CB", Lane::Working, true), &req).unwrap();
        assert_eq!(w.follow_up_on, Some(day(10)));
        assert_eq!(w.follow_up_time, NaiveTime::from_hms_opt(15, 30, 0));
        assert!(w.reset_retry);

        let req = SetStatus {
            code: "NI".into(),
            follow_up_on: Some(day(10)),
            ..Default::default()
        };
        let w = apply_status(&def("NI", Lane::Closed, false), &req).unwrap();
        assert_eq!(w.follow_up_on, None);
        assert_eq!(w.follow_up_time, None);
    }

    #[test]
    fn cb_without_a_date_is_refused() {
        let req = SetStatus {
            code: "CB".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&def("CB", Lane::Working, true), &req),
            Err(StatusError::FollowUpDateRequired)
        );
    }

    #[test]
    fn ms_needs_a_meeting_time() {
        let ms = def("MS", Lane::Meeting, false);
        let req = SetStatus {
            code: "MS".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&ms, &req),
            Err(StatusError::MeetingTimeRequired)
        );
        let at = DateTime::parse_from_rfc3339("2026-12-10T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let req = SetStatus {
            code: "MS".into(),
            meeting_at: Some(at),
            meeting_remarks: Some("  Demo of the mixer film ".into()),
            ..Default::default()
        };
        let w = apply_status(&ms, &req).unwrap();
        assert_eq!(w.meeting_at, Some(at));
        assert_eq!(w.meeting_remarks.as_deref(), Some("Demo of the mixer film"));
    }

    #[test]
    fn closed_lane_clears_follow_up_and_retry() {
        let req = SetStatus {
            code: "NI".into(),
            follow_up_on: Some(day(12)),
            lost_reason: Some("Budget".into()),
            ..Default::default()
        };
        let w = apply_status(&def("NI", Lane::Closed, false), &req).unwrap();
        assert_eq!(w.lane, Lane::Closed);
        assert_eq!((w.follow_up_on, w.follow_up_time), (None, None));
        assert!(w.reset_retry);
        assert_eq!(w.lost_reason.as_deref(), Some("Budget"));
        // A working status drops a stray lost reason.
        let req = SetStatus {
            code: "DC".into(),
            lost_reason: Some("Budget".into()),
            ..Default::default()
        };
        let w = apply_status(&def("DC", Lane::Working, false), &req).unwrap();
        assert_eq!(w.lost_reason, None);
    }

    #[test]
    fn nr_keeps_counting_tries() {
        let req = SetStatus {
            code: "NR".into(),
            ..Default::default()
        };
        let w = apply_status(&def("NR", Lane::Working, false), &req).unwrap();
        assert!(!w.reset_retry);
    }

    #[test]
    fn a_mismatched_definition_is_unknown() {
        let req = SetStatus {
            code: "XX".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&def("CB", Lane::Working, true), &req),
            Err(StatusError::UnknownStatus)
        );
    }

    #[test]
    fn auto_no_response_only_from_early_statuses() {
        for c in ["UNKNOWN", "NR", "FU"] {
            assert!(may_auto_no_response(c), "{c}");
        }
        // NC is closed (the owner, 23 Dec): an unanswered call must not reopen it as NR.
        for c in ["NC", "CB", "MS", "DC", "CO", "NI", "FP", "MB"] {
            assert!(!may_auto_no_response(c), "{c}");
        }
    }

    #[test]
    fn only_untouched_leads_count_tries() {
        for c in ["UNKNOWN", "FU", "NR", "NC"] {
            assert!(counts_tries(c), "{c}");
        }
        // A lead someone qualified is never parked or moved on by unanswered calls (sdr #1).
        for c in [
            "CB", "MB", "MS", "FP", "DC", "CO", "NI", "FOK", "LO", "NS", "XX",
        ] {
            assert!(!counts_tries(c), "{c}");
        }
    }

    #[test]
    fn company_onboarded_only_by_onboarding() {
        for from in ["DC", "MS", "UNKNOWN", "NI"] {
            assert_eq!(
                plain_change(from, "CO"),
                Err(StatusError::OnboardInstead),
                "{from}"
            );
        }
        assert_eq!(plain_change("CO", "CO"), Ok(()));
        assert_eq!(plain_change("CO", "NI"), Ok(()));
        assert_eq!(plain_change("DC", "MS"), Ok(()));
        assert_eq!(StatusError::OnboardInstead.code(), "onboard_instead");
    }

    #[test]
    fn names_give_the_code_and_label_and_never_a_raw_key_for_a_removed_one() {
        let n = StatusNames::new([("UNKNOWN".into(), "UNK".into(), "Unknown".into())]);
        assert_eq!(n.code("UNKNOWN"), "UNK");
        assert_eq!(n.label("UNKNOWN"), "Unknown");
        assert!(n.has("UNKNOWN") && !n.has("GONE"));
        assert_eq!(n.label("GONE"), REMOVED_LABEL);
        assert_eq!(n.code("GONE"), "GONE");
    }
    #[test]
    fn the_nine_are_the_system_statuses_and_three_are_set_one_by_one() {
        for k in ["UNKNOWN", "NR", "RE", "NNF", "MS", "CO", "DC", "FU", "CB"] {
            assert!(is_system(k), "{k}");
        }
        for k in ["NC", "FP", "NI", "co", "cb", "DC_IRRELEVANT"] {
            assert!(!is_system(k), "{k}");
        }
        for k in ["MS", "DC", "CO"] {
            assert!(set_one_by_one(k), "{k}");
        }
        for k in ["UNKNOWN", "NR", "FU", "NI", "CB"] {
            assert!(!set_one_by_one(k), "{k}");
        }
    }

    #[test]
    fn a_shown_code_is_one_to_twelve_of_a_z_0_9_and_underscore() {
        for c in ["A", "HP", "A_1", "ABCDEFGHIJKL", "1A", "_"] {
            assert!(valid_short_code(c), "{c}");
        }
        for c in ["", "hp", "ABCDEFGHIJKLM", "A B", "É", "A-B"] {
            assert!(!valid_short_code(c), "{c}");
        }
        assert_eq!(clean_short_code("  hp2 "), "HP2");
    }

    #[test]
    fn the_suggestion_matches_the_web() {
        assert_eq!(suggest_code("Hot prospect", &[]), "HP");
        assert_eq!(suggest_code("Asked for a brochure", &[]), "AFAB");
        assert_eq!(suggest_code("One two three four five six", &[]), "OTTF");
        assert_eq!(suggest_code("Interested", &[]), "INTE");
        assert_eq!(suggest_code("No", &[]), "NO");
        assert_eq!(suggest_code("Hot prospect", &["hp"]), "HP2");
        assert_eq!(suggest_code("Hot prospect", &["HP", "HP2"]), "HP3");
        assert_eq!(suggest_code("  Q3 -- re-engage! ", &[]), "QRE");
        assert_eq!(suggest_code("   ", &[]), "");
        assert_eq!(suggest_code("---", &[]), "");
        for n in ["x", "Hot prospect", "a b c d e f", "9 lives"] {
            assert!(valid_short_code(&suggest_code(n, &[])), "{n}");
        }
    }

    #[test]
    fn a_new_key_is_the_code_or_the_code_and_a_digit() {
        let taken = |used: &'static [&'static str]| move |k: &str| used.contains(&k);
        assert_eq!(key_for("HP", taken(&[])), "HP");
        assert_eq!(key_for("HP", taken(&["HP"])), "HP2");
        assert_eq!(key_for("HP", taken(&["HP", "HP2"])), "HP3");
        assert_eq!(key_for("9L", taken(&[])), "S9L");
        assert_eq!(key_for("_X", taken(&[])), "S_X");
    }

    #[test]
    fn what_a_person_typed_means_shown_code_first_then_key_then_name() {
        let n = StatusNames::new([
            ("CB".into(), "RB".into(), "Ring back".into()),
            ("CB2".into(), "CB".into(), "Cold back".into()),
            ("NR".into(), "NR".into(), "No response".into()),
        ]);
        assert_eq!(n.key_of("rb").as_deref(), Some("CB"));
        assert_eq!(n.key_of(" CB ").as_deref(), Some("CB2"));
        assert_eq!(n.key_of("cb2").as_deref(), Some("CB2"));
        assert_eq!(n.key_of("no  RESPONSE").as_deref(), Some("NR"));
        assert_eq!(n.key_of("ring back").as_deref(), Some("CB"));
        assert_eq!(n.key_of("whatever"), None);
        assert_eq!(n.key_of("  "), None);
        assert_eq!(
            messages::move_to_required(1),
            "Pick a status to move its 1 person to."
        );
        assert_eq!(
            messages::move_to_required(3),
            "Pick a status to move its 3 people to."
        );
    }
}
