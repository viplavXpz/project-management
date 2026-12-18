//! Plan 8 H3: the project history as sentences for the decision-history export (D4).
//!
//! A port of the *what happened* half of `web/src/lib/project/history.ts` (studio wording):
//! the export puts who decided, how, when and the note in columns of their own, so [`line`]
//! is the sentence without its "by …" / "for the client by …" tail. Two deliberate differences
//! from the screen: every day carries its year ("2 Dec 2026"), because an export is read later
//! and out of context; and a reason (a date change's, a withdrawal's, a declined extra round's or
//! a reopened review's) is part of the sentence (` · Reason: “…”`), because the export has no
//! detail line. The wording test (`history_lines_match_web_wording`) copies its cases from
//! `history.test.ts`; when the web wording changes, change both.

use chrono::NaiveDate;
use serde_json::Value;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A calendar day as "2 Dec 2026".
pub fn day_text(day: NaiveDate) -> String {
    use chrono::Datelike;
    format!(
        "{} {} {}",
        day.day(),
        MONTHS[day.month0() as usize],
        day.year()
    )
}

fn day_of(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .map(day_text)
}

fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

/// D34: plan snapshots are never "versions" to people: the first is the plan, later ones updates.
fn plan_name(f: &Value) -> &'static str {
    if int(f, "version").unwrap_or(1) > 1 {
        "Plan update"
    } else {
        "Plan"
    }
}

fn final_name(f: &Value) -> String {
    let n = int(f, "client_number").unwrap_or(0);
    match text(f, "label") {
        Some(label) => format!("Final {n}: {label}"),
        None => format!("Final {n}"),
    }
}

fn milestone(f: &Value) -> &str {
    text(f, "milestone_name").unwrap_or("a milestone")
}

/// "Version 2 of Hero film" (or the milestone alone when no version is named).
fn review_target(f: &Value) -> String {
    match int(f, "version_client_number") {
        Some(n) if n > 0 => format!("Version {n} of {}", milestone(f)),
        _ => milestone(f).to_string(),
    }
}

fn change_text(f: &Value, verb: &str) -> String {
    let m = milestone(f);
    match text(f, "change_kind") {
        Some("move") => {
            let from = day_of(f, "from").unwrap_or_default();
            match day_of(f, "to") {
                Some(to) => format!("New date for {m} {verb}: {from} → {to}"),
                None => format!("New date for {m} {verb}: {from} →"),
            }
        }
        Some("remove") => format!("Removing {m} from the plan {verb}"),
        _ => format!("Making {m} studio-only {verb}"),
    }
}

fn with_reason(sentence: String, f: &Value) -> String {
    match text(f, "reason") {
        Some(r) => format!("{sentence} · Reason: “{r}”"),
        None => sentence,
    }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What happened, as one sentence (no actor, no note). An unknown kind reads as its key, so a
/// later kind is never silently dropped from an export.
pub fn line(kind: &str, facts: &Value) -> String {
    let f = facts;
    let round = match int(f, "round") {
        Some(r) => format!(" (round {r})"),
        None => String::new(),
    };
    match kind {
        "plan_confirmed" => format!("{} confirmed", plan_name(f)),
        "date_change_approved" => with_reason(change_text(f, "agreed"), f),
        "date_change_declined" => with_reason(change_text(f, "declined"), f),
        "finals_released" => format!("{} delivered", final_name(f)),
        "finals_withdrawn" => with_reason(format!("{} taken back", final_name(f)), f),
        // Owner answer 1: comments that joined a round the studio had not started on.
        "feedback_sent" if f.get("added") == Some(&Value::Bool(true)) => {
            let to = int(f, "round").map(|r| format!(" to round {r}"));
            format!(
                "{} added{} on {}",
                plural(int(f, "comments").unwrap_or(0), "comment", "comments"),
                to.unwrap_or_default(),
                review_target(f)
            )
        }
        "feedback_sent" => format!("Feedback sent on {}{round}", review_target(f)),
        "items_approved" => format!(
            "{} approved on {}",
            plural(int(f, "items_approved").unwrap_or(0), "item", "items"),
            review_target(f)
        ),
        "version_approved" => format!("{} approved", review_target(f)),
        "changes_checked" => format!(
            "{} checked on {}",
            plural(int(f, "checked").unwrap_or(0), "change", "changes"),
            review_target(f)
        ),
        "extra_round_requested" => format!("Extra round asked for on {}{round}", review_target(f)),
        "extra_round_decided" => {
            let verb = if text(f, "decision") == Some("declined") {
                "not accepted"
            } else {
                "accepted"
            };
            let n = int(f, "round").map(|r| format!(" {r}")).unwrap_or_default();
            with_reason(format!("Extra round{n} {verb}"), f)
        }
        "review_reopened" => with_reason(format!("Review of {} reopened", milestone(f)), f),
        // 0128: the studio's delay rows.
        "dates_shifted" if text(f, "cause") == Some("studio_late") => {
            format!("Dates updated from {}", milestone(f))
        }
        "dates_shifted" => format!(
            "Dates moved by {} after the feedback on {}",
            plural(int(f, "days").unwrap_or(0), "working day", "working days"),
            milestone(f)
        ),
        "project_paused" => with_reason(
            format!(
                "On hold from {}",
                day_of(f, "paused_on").unwrap_or_default()
            ),
            f,
        ),
        "project_resumed" if f.get("moved") == Some(&Value::Bool(true)) => {
            let days = plural(int(f, "days").unwrap_or(0), "working day", "working days");
            // Both sides read it: no "dates moved" when none the client reads did.
            if f.get("moves")
                .and_then(Value::as_array)
                .is_some_and(|m| !m.is_empty())
            {
                format!("Back on, dates moved by {days}")
            } else {
                format!("Back on after {days}")
            }
        }
        "project_resumed" => "Back on, dates kept".to_string(),
        other => other.to_string(),
    }
}

/// What the decision was about, for the export's "Item" column: the plan ("Plan update 2" for
/// the plan's third snapshot), the milestone of a date change, the final, or the milestone,
/// version and round of a review event.
pub fn item(kind: &str, facts: &Value) -> String {
    let f = facts;
    match kind {
        "plan_confirmed" => match int(f, "version") {
            Some(v) if v > 1 => format!("Plan update {}", v - 1),
            _ => "Plan".to_string(),
        },
        "date_change_approved" | "date_change_declined" => milestone(f).to_string(),
        "finals_released" | "finals_withdrawn" => final_name(f),
        "project_paused" | "project_resumed" => "Project".to_string(),
        _ => {
            let mut parts = vec![milestone(f).to_string()];
            if let Some(n) = int(f, "version_client_number").filter(|n| *n > 0) {
                parts.push(format!("Version {n}"));
            }
            if let Some(r) = int(f, "round") {
                parts.push(format!("Round {r}"));
            }
            parts.join(" · ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Cases copied from `web/src/lib/project/history.test.ts` (studio wording): the web's
    /// sentence up to its actor ("by …", "· by …", "for the client by …"), with years on every
    /// day, and the reason in the sentence instead of the detail line.
    #[test]
    fn history_lines_match_web_wording() {
        let hero = |extra: Value| {
            let mut v = json!({ "milestone_name": "Hero film", "version_client_number": 2 });
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let cases: Vec<(&str, Value, &str)> = vec![
            ("plan_confirmed", json!({ "version": 1 }), "Plan confirmed"),
            (
                "plan_confirmed",
                json!({ "version": 2 }),
                "Plan update confirmed",
            ),
            (
                "date_change_approved",
                json!({ "change_kind": "move", "milestone_name": "Storyboard", "from": "2026-12-28", "to": "2027-01-04" }),
                "New date for Storyboard agreed: 28 Dec 2026 → 4 Jan 2027",
            ),
            (
                "date_change_approved",
                json!({ "change_kind": "move", "milestone_name": "Storyboard", "from": "2026-12-10", "to": "2026-12-14", "reason": "More time for review" }),
                "New date for Storyboard agreed: 10 Dec 2026 → 14 Dec 2026 · Reason: “More time for review”",
            ),
            (
                "date_change_declined",
                json!({ "change_kind": "remove", "milestone_name": "Storyboard", "from": "2026-12-10" }),
                "Removing Storyboard from the plan declined",
            ),
            (
                "date_change_approved",
                json!({ "change_kind": "make_internal", "milestone_name": "Lighting", "from": "2026-12-10" }),
                "Making Lighting studio-only agreed",
            ),
            (
                "finals_released",
                json!({ "client_number": 1 }),
                "Final 1 delivered",
            ),
            (
                "finals_released",
                json!({ "client_number": 2, "label": "Hero shots" }),
                "Final 2: Hero shots delivered",
            ),
            (
                "finals_withdrawn",
                json!({ "client_number": 1, "reason": "Wrong grade." }),
                "Final 1 taken back · Reason: “Wrong grade.”",
            ),
            (
                "feedback_sent",
                hero(json!({ "round": 2, "comments": 3 })),
                "Feedback sent on Version 2 of Hero film (round 2)",
            ),
            (
                "feedback_sent",
                hero(json!({ "round": 1, "comments": 2, "added": true })),
                "2 comments added to round 1 on Version 2 of Hero film",
            ),
            (
                "items_approved",
                hero(json!({ "round": 2, "items_approved": 1 })),
                "1 item approved on Version 2 of Hero film",
            ),
            (
                "version_approved",
                hero(json!({ "items_approved": 3 })),
                "Version 2 of Hero film approved",
            ),
            (
                "extra_round_requested",
                hero(json!({ "round": 4 })),
                "Extra round asked for on Version 2 of Hero film (round 4)",
            ),
            (
                "changes_checked",
                hero(json!({ "checked": 2 })),
                "2 changes checked on Version 2 of Hero film",
            ),
            (
                "changes_checked",
                hero(json!({ "checked": 1 })),
                "1 change checked on Version 2 of Hero film",
            ),
            (
                "extra_round_decided",
                hero(json!({ "round": 4, "decision": "declined", "reason": "Out of scope." })),
                "Extra round 4 not accepted · Reason: “Out of scope.”",
            ),
            (
                "extra_round_decided",
                hero(json!({ "round": 4, "decision": "approved" })),
                "Extra round 4 accepted",
            ),
            (
                "review_reopened",
                json!({ "milestone_name": "Hero film", "reason": "One more pass." }),
                "Review of Hero film reopened · Reason: “One more pass.”",
            ),
            (
                "dates_shifted",
                json!({ "milestone_name": "Look", "days": 3 }),
                "Dates moved by 3 working days after the feedback on Look",
            ),
            (
                "project_paused",
                json!({ "paused_on": "2027-01-11", "reason": "Waiting for artwork." }),
                "On hold from 11 Jan 2027 · Reason: “Waiting for artwork.”",
            ),
            (
                "project_resumed",
                json!({ "days": 10, "moved": true, "moves": [{ "milestone_name": "Look" }] }),
                "Back on, dates moved by 10 working days",
            ),
            (
                "project_resumed",
                json!({ "days": 10, "moved": true, "moves": [] }),
                "Back on after 10 working days",
            ),
            (
                "project_resumed",
                json!({ "moved": false }),
                "Back on, dates kept",
            ),
        ];
        for (kind, facts, want) in cases {
            assert_eq!(line(kind, &facts), want, "{kind} {facts}");
        }
    }

    #[test]
    fn every_kind_has_a_sentence_and_unknown_kinds_read_as_their_key() {
        for kind in [
            "plan_confirmed",
            "date_change_approved",
            "date_change_declined",
            "finals_released",
            "finals_withdrawn",
            "feedback_sent",
            "items_approved",
            "version_approved",
            "extra_round_requested",
            "extra_round_decided",
            "review_reopened",
            "changes_checked",
            "dates_shifted",
            "project_paused",
            "project_resumed",
        ] {
            let l = line(kind, &json!({}));
            assert!(!l.is_empty() && l != kind, "{kind}: {l}");
            assert!(!l.to_lowercase().contains("override") && !l.contains("proxy"));
        }
        assert_eq!(line("something_new", &json!({})), "something_new");
    }

    #[test]
    fn items_name_plan_updates_milestones_finals_and_rounds() {
        assert_eq!(item("plan_confirmed", &json!({ "version": 1 })), "Plan");
        assert_eq!(
            item("plan_confirmed", &json!({ "version": 3 })),
            "Plan update 2"
        );
        assert_eq!(
            item(
                "date_change_approved",
                &json!({ "milestone_name": "Storyboard" })
            ),
            "Storyboard"
        );
        assert_eq!(
            item(
                "finals_released",
                &json!({ "client_number": 2, "label": "Hero" })
            ),
            "Final 2: Hero"
        );
        assert_eq!(
            item(
                "feedback_sent",
                &json!({ "milestone_name": "Hero film", "version_client_number": 2, "round": 1 })
            ),
            "Hero film · Version 2 · Round 1"
        );
        assert_eq!(
            item("review_reopened", &json!({ "milestone_name": "Hero film" })),
            "Hero film"
        );
    }

    #[test]
    fn days_always_carry_the_year() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert_eq!(day_text(d), "2 Dec 2026");
    }
}
