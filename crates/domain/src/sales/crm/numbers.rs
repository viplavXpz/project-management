//! Useless numbers (the owner, 23 Dec 2026): which of a lead's numbers is main, when a lead is
//! left with no number to call, and the one-off tidy of the numbers stored before the rule.
//!
//! Pure rules only; the SQL lives in `db::sales::crm::numbers`.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::sales::phone::{PhoneClass, PhoneKind, classify_phone};

/// The "why" of a lead closed as NNF for having no number to call.
pub const NO_MOBILE: &str = "No mobile number to call";

/// The marker (`data.rule`) on the history entry of a lead [`closes_for_no_number`] closed: only
/// such a lead is put back when a mobile comes ([`reopens`]); NNF set by a person or an import
/// never is.
pub const RULE_NO_MOBILE: &str = "no_mobile";

/// The history entry of a lead the rule closed, put back by a mobile number.
pub const BACK_IN_PLAY: &str = "A mobile number was added: back in play";

/// Its why.
pub const BACK_WHY: &str = "A mobile number was added";

/// The statuses of a lead no rep has moved on yet (New, Fresh, No response): the only ones the
/// rule closes. A lead a rep moved on (call back, brochure, meeting, ...) stays open with only
/// office lines, and is followed up by email (the owner, 23 Dec).
pub const UNTOUCHED: [&str; 3] = ["UNKNOWN", "FU", "NR"];

/// Whether a lead is closed as NNF after a write to its numbers: it is open in the working lane
/// at an untouched status ([`UNTOUCHED`]; a meeting or discovery call is never closed by a
/// number; an unknown caller waits in the Inbox), it has no number to call and none that is unreadable (a rep may still correct that
/// one), it does not wait for Apollo's "Find numbers" (closed only when the wait ends with no
/// mobile), and it has hidden numbers, or `emptied`: the write took its last number away. Reps
/// cannot keep such a lead open by saying a number works (the owner, 23 Dec).
#[allow(clippy::too_many_arguments)]
pub fn closes_for_no_number(
    status: &str,
    lane: &str,
    unknown_caller: bool,
    callable: bool,
    unreadable: bool,
    any: bool,
    emptied: bool,
    waiting: bool,
) -> bool {
    UNTOUCHED.contains(&status)
        && lane == "working"
        && !unknown_caller
        && !callable
        && !unreadable
        && !waiting
        && (any || emptied)
}

/// Whether a lead is put back in play after a write to its numbers: it has a number to call
/// now, and it is still at NNF as the rule closed it (`closed_by_rule`: its latest outcome is the
/// rule's close, marked [`RULE_NO_MOBILE`]).
pub fn reopens(status: &str, lane: &str, callable: bool, closed_by_rule: bool) -> bool {
    callable && closed_by_rule && status == "NNF" && lane == "closed"
}

/// One stored number, as the tidy reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPhone {
    pub id: Uuid,
    pub person: Uuid,
    pub e164: String,
    pub valid: bool,
    pub usable: bool,
    pub kind: Option<PhoneKind>,
    pub is_main: bool,
    pub created_at: DateTime<Utc>,
    /// It came in as the company's number, as far as can be known (see `db`).
    pub corporate: bool,
    /// Of those, it is known only because it equals the company's own phone (a guess the server
    /// operator checks on the dry run before `--apply`).
    pub company_match: bool,
}

/// A lead with numbers, as the tidy reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadState {
    pub person: Uuid,
    pub status: String,
    pub lane: String,
    pub unknown_caller: bool,
    /// It waits for a number from Apollo's "Find numbers": not closed yet.
    pub waiting: bool,
}

/// What the tidy changes. Counts only in [`TidyCounts`]; ids so the writer can apply it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TidyPlan {
    /// Numbers whose `usable` or `kind` changes.
    pub classify: Vec<(Uuid, PhoneClass)>,
    /// Numbers that stop being main, then those that become it.
    pub main_off: Vec<Uuid>,
    pub main_on: Vec<Uuid>,
    /// Leads closed as NNF.
    pub close: Vec<Uuid>,
    pub counts: TidyCounts,
}

/// What the tidy found, in numbers only: never a name or a phone number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TidyCounts {
    pub numbers: usize,
    /// By kind, after the tidy (`not_a_number` for an unreadable one).
    pub by_kind: BTreeMap<String, usize>,
    /// Numbers classified for the first time, and those whose usable flag changed.
    pub newly_classified: usize,
    pub made_unusable: usize,
    pub made_usable: usize,
    /// Numbers called corporate because they came in as the company's (an import row, the
    /// company's own number) though not stored as such.
    pub corporate_found: usize,
    /// Of those, the numbers hidden only because they equal the company's phone, and of those
    /// the ones that are mobiles (worth a look before `--apply`).
    pub company_phone_hidden: usize,
    pub company_phone_mobiles: usize,
    pub mains_removed: usize,
    pub mains_set: usize,
    /// Open leads closed as NNF, by their status before.
    pub closed_by_status: BTreeMap<String, usize>,
    /// Leads left with only hidden numbers that the tidy does not close: already closed, in a
    /// meeting or discovery call, or an unknown caller waiting in the Inbox.
    pub left_closed: usize,
    pub left_meeting: usize,
    pub left_unknown_caller: usize,
    pub left_waiting: usize,
    /// Working leads a rep has moved on (not New, Fresh or No response): followed up by email.
    pub left_moved_on: usize,
}

impl TidyCounts {
    pub fn closed(&self) -> usize {
        self.closed_by_status.values().sum()
    }

    /// The report, one fact a line.
    pub fn lines(&self) -> Vec<String> {
        let mut out = vec![format!("numbers: {}", self.numbers)];
        for (k, n) in &self.by_kind {
            out.push(format!("  {k}: {n}"));
        }
        out.push(format!("newly classified: {}", self.newly_classified));
        out.push(format!("made not usable: {}", self.made_unusable));
        out.push(format!("made usable again: {}", self.made_usable));
        out.push(format!(
            "company numbers found (import rows, company's number): {}",
            self.corporate_found
        ));
        out.push(format!(
            "numbers hidden because they equal the company's phone: {}",
            self.company_phone_hidden
        ));
        if self.company_phone_mobiles > 0 {
            out.push(format!(
                "  of them mobiles (check before --apply): {}",
                self.company_phone_mobiles
            ));
        }
        out.push(format!("main numbers removed: {}", self.mains_removed));
        out.push(format!("main numbers set: {}", self.mains_set));
        out.push(format!("open leads closed as NNF: {}", self.closed()));
        for (s, n) in &self.closed_by_status {
            out.push(format!("  from {s}: {n}"));
        }
        out.push(format!(
            "leads with only hidden numbers left as they are: {} closed already, {} in a meeting \
             or discovery call, {} unknown callers, {} waiting for Apollo's numbers, {} moved on \
             by a rep (followed up by email)",
            self.left_closed,
            self.left_meeting,
            self.left_unknown_caller,
            self.left_waiting,
            self.left_moved_on
        ));
        out
    }
}

/// The tidy of every stored number: classify each (a number known to be the company's stays
/// corporate), make the main number of each lead its first usable one (its current main when
/// that is usable), and close the open leads left with only hidden numbers. Running it again
/// changes nothing.
pub fn plan_tidy(phones: &[StoredPhone], leads: &[LeadState]) -> TidyPlan {
    let mut plan = TidyPlan::default();
    let c = &mut plan.counts;
    c.numbers = phones.len();
    let mut by_person: HashMap<Uuid, Vec<(&StoredPhone, PhoneClass)>> = HashMap::new();
    for p in phones {
        let corporate = p.corporate || p.kind == Some(PhoneKind::Corporate);
        let class = classify_phone(&p.e164, p.valid, corporate);
        if corporate && p.kind != Some(PhoneKind::Corporate) && p.valid {
            c.corporate_found += 1;
            if p.company_match {
                c.company_phone_hidden += 1;
                if classify_phone(&p.e164, true, false).usable {
                    c.company_phone_mobiles += 1;
                }
            }
        }
        let label = if p.valid {
            class.kind.as_str()
        } else {
            "not_a_number"
        };
        *c.by_kind.entry(label.to_string()).or_default() += 1;
        if p.kind.is_none() {
            c.newly_classified += 1;
        }
        if p.usable != class.usable {
            if class.usable {
                c.made_usable += 1;
            } else if p.valid {
                c.made_unusable += 1;
            }
        }
        if p.kind != Some(class.kind) || p.usable != class.usable {
            plan.classify.push((p.id, class));
        }
        by_person.entry(p.person).or_default().push((p, class));
    }
    let callable = |p: &StoredPhone, k: &PhoneClass| p.valid && k.usable;
    let hidden = |p: &StoredPhone, k: &PhoneClass| p.valid && !k.usable;
    for numbers in by_person.values_mut() {
        numbers.sort_by_key(|(p, _)| (p.created_at, p.id));
        let main = numbers.iter().find(|(p, _)| p.is_main);
        let keep = main.filter(|(p, k)| !hidden(p, k));
        let want = keep
            .or_else(|| numbers.iter().find(|(p, k)| callable(p, k)))
            .or_else(|| numbers.iter().find(|(p, _)| !p.valid))
            .map(|(p, _)| p.id);
        let now = main.map(|(p, _)| p.id);
        if now != want {
            if let Some(id) = now {
                plan.main_off.push(id);
                c.mains_removed += 1;
            }
            if let Some(id) = want {
                plan.main_on.push(id);
                c.mains_set += 1;
            }
        }
    }
    for lead in leads {
        let Some(numbers) = by_person.get(&lead.person) else {
            continue;
        };
        let only_hidden = !numbers.is_empty() && numbers.iter().all(|(p, k)| hidden(p, k));
        if !only_hidden {
            continue;
        }
        if closes_for_no_number(
            &lead.status,
            &lead.lane,
            lead.unknown_caller,
            false,
            false,
            true,
            false,
            lead.waiting,
        ) {
            plan.close.push(lead.person);
            *c.closed_by_status.entry(lead.status.clone()).or_default() += 1;
        } else if lead.lane == "closed" {
            c.left_closed += 1;
        } else if lead.unknown_caller {
            c.left_unknown_caller += 1;
        } else if lead.waiting && lead.lane == "working" {
            c.left_waiting += 1;
        } else if lead.lane == "working" {
            c.left_moved_on += 1;
        } else {
            c.left_meeting += 1;
        }
    }
    plan.close.sort();
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + s, 0).unwrap()
    }

    fn phone(n: u128, person: u128, e164: &str, main: bool) -> StoredPhone {
        StoredPhone {
            id: Uuid::from_u128(n),
            person: Uuid::from_u128(person),
            e164: e164.into(),
            valid: true,
            usable: true,
            kind: None,
            is_main: main,
            created_at: at(n as i64),
            corporate: false,
            company_match: false,
        }
    }

    fn lead(person: u128, status: &str, lane: &str) -> LeadState {
        LeadState {
            person: Uuid::from_u128(person),
            status: status.into(),
            lane: lane.into(),
            unknown_caller: false,
            waiting: false,
        }
    }

    const MOBILE: &str = "+919876501234";
    const BANGALORE: &str = "+918041234567";
    const TOLL_FREE: &str = "+9118001234567";

    #[test]
    fn a_landline_main_steps_down_for_the_mobile() {
        let phones = [phone(1, 10, BANGALORE, true), phone(2, 10, MOBILE, false)];
        let plan = plan_tidy(&phones, &[lead(10, "FU", "working")]);
        assert_eq!(plan.main_off, vec![Uuid::from_u128(1)]);
        assert_eq!(plan.main_on, vec![Uuid::from_u128(2)]);
        assert!(plan.close.is_empty());
        assert_eq!(plan.counts.made_unusable, 1);
        assert_eq!(plan.counts.newly_classified, 2);
        assert_eq!(plan.classify.len(), 2);
    }

    #[test]
    fn an_open_lead_with_only_office_lines_is_closed_and_a_closed_one_is_left() {
        let phones = [
            phone(1, 10, BANGALORE, true),
            phone(2, 10, TOLL_FREE, false),
            phone(3, 11, BANGALORE, true),
            phone(4, 12, BANGALORE, true),
            phone(5, 13, BANGALORE, true),
        ];
        let mut caller = lead(13, "FU", "working");
        caller.unknown_caller = true;
        let plan = plan_tidy(
            &phones,
            &[
                lead(10, "NR", "working"),
                lead(11, "NI", "closed"),
                lead(12, "MS", "meeting"),
                caller,
            ],
        );
        assert_eq!(plan.close, vec![Uuid::from_u128(10)]);
        assert_eq!(plan.counts.closed_by_status.get("NR"), Some(&1));
        assert_eq!(
            (
                plan.counts.left_closed,
                plan.counts.left_meeting,
                plan.counts.left_unknown_caller
            ),
            (1, 1, 1)
        );
        // No main number for any of them.
        assert_eq!(plan.main_off.len(), 4);
        assert!(plan.main_on.is_empty());
    }

    #[test]
    fn a_company_number_is_hidden_even_a_mobile_and_stays_so() {
        let mut corp = phone(1, 10, MOBILE, true);
        corp.corporate = true;
        let plan = plan_tidy(&[corp.clone()], &[lead(10, "FU", "working")]);
        assert_eq!(plan.counts.corporate_found, 1);
        assert_eq!(plan.close, vec![Uuid::from_u128(10)]);
        // Stored corporate since: still corporate, though nothing else says so.
        let mut stored = corp;
        stored.corporate = false;
        stored.kind = Some(PhoneKind::Corporate);
        stored.usable = false;
        stored.is_main = false;
        let again = plan_tidy(&[stored], &[lead(10, "NNF", "closed")]);
        assert!(again.classify.is_empty() && again.main_on.is_empty() && again.close.is_empty());
        assert_eq!(again.counts.corporate_found, 0);
    }

    #[test]
    fn an_unreadable_number_keeps_the_lead_open() {
        let mut bad = phone(2, 10, "12345", false);
        bad.valid = false;
        let plan = plan_tidy(
            &[phone(1, 10, BANGALORE, true), bad],
            &[lead(10, "FU", "working")],
        );
        assert!(plan.close.is_empty());
        // The unreadable one becomes main, as a rep may correct it.
        assert_eq!(plan.main_on, vec![Uuid::from_u128(2)]);
        assert_eq!(plan.counts.by_kind.get("not_a_number"), Some(&1));
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let phones = [phone(1, 10, BANGALORE, true), phone(2, 10, MOBILE, false)];
        let first = plan_tidy(&phones, &[lead(10, "FU", "working")]);
        let applied: Vec<StoredPhone> = phones
            .iter()
            .map(|p| {
                let k = first.classify.iter().find(|(id, _)| *id == p.id).unwrap().1;
                StoredPhone {
                    usable: k.usable,
                    kind: Some(k.kind),
                    is_main: first.main_on.contains(&p.id),
                    ..p.clone()
                }
            })
            .collect();
        let second = plan_tidy(&applied, &[lead(10, "FU", "working")]);
        assert_eq!(second.classify, vec![]);
        assert_eq!((second.main_off.len(), second.main_on.len()), (0, 0));
        assert!(second.close.is_empty());
    }

    #[test]
    fn the_close_rule() {
        let close = |lane, unknown, callable, unreadable, any, emptied, waiting| {
            closes_for_no_number(
                "FU", lane, unknown, callable, unreadable, any, emptied, waiting,
            )
        };
        assert!(close("working", false, false, false, true, false, false));
        assert!(close("working", false, false, false, false, true, false));
        // A lead added with no number at all, never touched: left for Find number.
        assert!(!close("working", false, false, false, false, false, false));
        assert!(!close("working", false, true, false, true, false, false));
        assert!(!close("working", false, false, true, true, false, false));
        assert!(!close("meeting", false, false, false, true, false, false));
        assert!(!close("closed", false, false, false, true, false, false));
        assert!(!close("working", true, false, false, true, false, false));
        // Waiting for Apollo's numbers: closed only when the wait ends with none.
        assert!(!close("working", false, false, false, true, true, true));
    }

    #[test]
    fn only_an_untouched_lead_closes() {
        for status in ["UNKNOWN", "FU", "NR"] {
            assert!(closes_for_no_number(
                status, "working", false, false, false, true, false, false
            ));
        }
        for status in ["CB", "MB", "FP", "FOK", "XYZ"] {
            assert!(
                !closes_for_no_number(status, "working", false, false, false, true, false, false),
                "{status} stays open"
            );
        }
    }

    #[test]
    fn the_tidy_leaves_a_lead_a_rep_moved_on() {
        let plan = plan_tidy(
            &[phone(1, 10, BANGALORE, true), phone(2, 11, BANGALORE, true)],
            &[lead(10, "CB", "working"), lead(11, "MB", "working")],
        );
        assert!(plan.close.is_empty());
        assert_eq!(plan.counts.left_moved_on, 2);
        assert!(
            plan.counts
                .lines()
                .join("\n")
                .contains("2 moved on by a rep")
        );
    }

    #[test]
    fn only_a_lead_the_rule_closed_comes_back_and_only_with_a_mobile() {
        assert!(reopens("NNF", "closed", true, true));
        assert!(!reopens("NNF", "closed", false, true), "no mobile yet");
        assert!(
            !reopens("NNF", "closed", true, false),
            "NNF set by a person or an import"
        );
        assert!(!reopens("FU", "working", true, true), "open already");
    }

    #[test]
    fn a_waiting_lead_is_left_for_the_wait() {
        let mut waiting = lead(10, "FU", "working");
        waiting.waiting = true;
        let plan = plan_tidy(&[phone(1, 10, BANGALORE, true)], &[waiting]);
        assert!(plan.close.is_empty());
        assert_eq!(plan.counts.left_waiting, 1);
    }

    #[test]
    fn numbers_hidden_for_equalling_the_companys_phone_are_counted_apart() {
        let mut guess = phone(1, 10, MOBILE, true);
        guess.corporate = true;
        guess.company_match = true;
        let mut land = phone(2, 11, BANGALORE, true);
        land.corporate = true;
        land.company_match = true;
        let mut column = phone(3, 12, "+919876501299", true);
        column.corporate = true;
        let plan = plan_tidy(
            &[guess, land, column],
            &[
                lead(10, "FU", "working"),
                lead(11, "FU", "working"),
                lead(12, "FU", "working"),
            ],
        );
        assert_eq!(plan.counts.corporate_found, 3);
        assert_eq!(plan.counts.company_phone_hidden, 2);
        assert_eq!(plan.counts.company_phone_mobiles, 1);
        let text = plan.counts.lines().join("\n");
        assert!(text.contains("numbers hidden because they equal the company's phone: 2"));
        assert!(text.contains("of them mobiles (check before --apply): 1"));
    }

    #[test]
    fn the_report_has_no_names_or_numbers() {
        let plan = plan_tidy(
            &[phone(1, 10, BANGALORE, true)],
            &[lead(10, "FU", "working")],
        );
        let text = plan.counts.lines().join("\n");
        assert!(text.contains("open leads closed as NNF: 1"));
        assert!(!text.contains("+91") && !text.contains("8041"));
    }
}
