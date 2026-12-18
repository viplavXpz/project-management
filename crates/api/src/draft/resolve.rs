//! What the helper's model says of a draft, by names, turned into the parts of a [`ProjectDraft`]
//! with ids: as the person (RLS), so only the templates, studio people and roles they see can
//! match. What it says is a change to the draft that is open (`super::change` applies it).
//! Whatever is unknown or ambiguous is left out of the draft and said in a [`ResolveNote`], for
//! the model to ask about or fix. A client's person, another studio's person or someone made up
//! never matches: only active studio people the person may give work to are looked at.
//!
//! The company stays a name: the draft's own evaluation finds the client or prospect it names
//! (`super::evaluate`), so the helper and the Create screen resolve it the same way.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{DraftCompany, DraftMilestone, ProjectDraft, Staff};

/// What the model says of the draft: everything by name, every field optional. A field left out
/// stays as the open draft has it (or, in a new draft, is the studio's usual).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedDraft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<String>,
    /// A template's name; `none` for no template; `usual` for the studio's usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The whole plan, when the person listed it: it replaces the draft's, and a milestone kept by
    /// name keeps its people and dates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestones: Option<Vec<NamedMilestone>>,
    /// People added to milestones, by milestone name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignments: Vec<NamedAssignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub client_people: Vec<NamedClientPerson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_limit: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback_send_mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qc_required: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_note: Option<String>,
    /// Added to the end of the brief note that is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_note_add: Option<String>,
    /// One milestone changed, added or removed each, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub milestone_changes: Vec<NamedMilestoneChange>,
    /// People at the client taken out of the draft, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_client_people: Vec<String>,
    /// Parts emptied, by their field's name (`template` goes back to the usual one, `milestones`
    /// back to the template's).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<String>,
    /// The person wants another project, not a change to the one that is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_project: Option<bool>,
    /// Anything else the model sent: said back as `unknown_field`, never used.
    #[serde(flatten)]
    pub other: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedMilestone {
    pub name: String,
    /// `internal`, `review` or `delivery`; left out: guessed from the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_days: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub people: Vec<String>,
}

/// A change to one milestone of the plan.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedMilestoneChange {
    /// `change` (when left out), `add` or `remove`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// The milestone's name as the plan has it, or the new one's.
    pub milestone: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// Its dates are worked out from the delivery again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_out_dates: Option<bool>,
    /// Where it goes: right after, or right before, this milestone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_people: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove_people: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedAssignment {
    pub milestone: String,
    pub people: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedClientPerson {
    pub name: String,
    /// The email or phone number exactly as the person typed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<String>,
    /// A client role's name; left out: Client lead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// Something of the named draft that was not used, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ResolveNote {
    /// `unknown_person`, `ambiguous_person`, `unknown_template`, `ambiguous_template`,
    /// `unknown_milestone`, `ambiguous_milestone` (two rows of the plan share the name), `invalid_date`, `contact_missing`, `contact_not_typed` (an email or
    /// number the person never wrote: refused, the client person left out), `unknown_role`,
    /// `unknown_field`, `too_many` (more milestones, people or client people than a draft holds:
    /// the rest left out), `unknown_client_person`, `final_delivery_stays` (the final delivery is
    /// not removed, moved or made another kind), `people_left_out` (the milestone they were on is
    /// not in the plan any more), `changed_meanwhile` (the person changed this part on the screen
    /// while the helper was working: theirs is kept, the helper's is not used).
    pub code: String,
    /// Where in the named draft: `milestones[1].people[0]`, `assignments[0].milestone`, ...
    pub field: String,
    /// The name that was given.
    pub given: String,
    /// The names it could be, for `ambiguous_*`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

pub(super) fn note(
    code: &str,
    field: impl Into<String>,
    given: &str,
    candidates: Vec<String>,
) -> ResolveNote {
    ResolveNote {
        code: code.into(),
        field: field.into(),
        given: given.into(),
        candidates,
    }
}

/// Lower case words.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == '.' || c == ',')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The one studio person `given` names: the whole name (any case), else everyone whose name
/// holds every word given ("Asha" is Asha Rao). `Err` with the candidates when more than one.
pub(super) fn person<'a>(
    people: &'a [Staff],
    given: &str,
) -> Result<Option<&'a Staff>, Vec<String>> {
    let want = words(given);
    if want.is_empty() {
        return Ok(None);
    }
    let whole: Vec<&Staff> = people.iter().filter(|s| words(&s.name) == want).collect();
    if whole.len() == 1 {
        return Ok(Some(whole[0]));
    }
    let partial: Vec<&Staff> = people
        .iter()
        .filter(|s| {
            let have = words(&s.name);
            want.iter().all(|w| have.contains(w))
        })
        .collect();
    match partial.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(one)),
        many => Err(many.iter().map(|s| s.name.clone()).collect()),
    }
}

pub(super) fn kind_of(kind: Option<&str>, name: &str) -> MilestoneKind {
    if let Some(k) = kind.and_then(|k| MilestoneKind::parse(&k.trim().to_lowercase())) {
        return k;
    }
    let n = name.trim().to_lowercase();
    // Only the delivery itself ("Final delivery", "Delivery"), not "Pre-delivery check".
    if n.starts_with("deliver") || n.starts_with("final deliver") {
        MilestoneKind::Delivery
    } else if n.contains("review") || n.contains("feedback") || n.contains("approval") {
        MilestoneKind::Review
    } else {
        MilestoneKind::Internal
    }
}

pub(super) fn day(
    raw: Option<&str>,
    field: String,
    notes: &mut Vec<ResolveNote>,
) -> Option<NaiveDate> {
    let raw = raw?.trim();
    if raw.is_empty() {
        return None;
    }
    match NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        Ok(d) => Some(d),
        Err(_) => {
            notes.push(note("invalid_date", field, raw, vec![]));
            None
        }
    }
}

/// Whether `contact` (an email address or a phone number) is in the person's own words `said`,
/// whole: an email exactly as one word of them (any letter case); a number as one number they
/// wrote, digit for digit, with at most a country code or a leading 0 in front (`98765 43210` is
/// `+91 98765 43210`). Nothing shortened, completed or spliced from two numbers counts.
pub fn typed(contact: &str, said: &str) -> bool {
    let contact = contact.trim();
    if contact.contains('@') {
        let wanted = contact.to_lowercase();
        return said
            .split(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        ',' | ';' | '<' | '>' | '(' | ')' | '"' | '\'' | '[' | ']'
                    )
            })
            .map(|w| w.trim_end_matches(['.', ':', '!', '?']).to_lowercase())
            .any(|w| w == wanted);
    }
    let digits: String = contact.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 6 {
        return false;
    }
    numbers_in(said).iter().any(|n| {
        let national = n.trim_start_matches('0');
        *n == digits
            || (national.len() >= 8
                && digits.ends_with(national)
                && digits.len() - national.len() <= 3)
    })
}

/// The digits of each phone number in `text`: digits, with a space, dash, dot or bracket between
/// them only where a digit follows at once (`98765 43210`, `(022) 2345-6789`); anything else
/// (a slash, a comma, a word) ends the number.
fn numbers_in(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut current = String::new();
    for (i, ch) in chars.iter().enumerate() {
        if ch.is_ascii_digit() {
            current.push(*ch);
            continue;
        }
        let joins = matches!(ch, ' ' | '-' | '.' | '(' | ')')
            && chars
                .get(i + 1)
                .is_some_and(|n| n.is_ascii_digit() || *n == '(');
        let opens = matches!(ch, '+' | '(') && current.is_empty();
        if joins || opens {
            continue;
        }
        if !current.is_empty() {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Whether `given` asks for the studio's usual template by a word for it.
pub(super) fn says_usual(given: &str) -> bool {
    ["usual", "default", "the usual", "usual template"]
        .contains(&given.trim().to_lowercase().as_str())
}

/// The studio person `given` names; one who is unknown, or could be several, is said in `notes`.
pub(super) fn find_person(
    people: &[Staff],
    given: &str,
    field: String,
    notes: &mut Vec<ResolveNote>,
) -> Option<Uuid> {
    match person(people, given) {
        Ok(Some(s)) => Some(s.id),
        Ok(None) => {
            notes.push(note("unknown_person", field, given, vec![]));
            None
        }
        Err(candidates) => {
            notes.push(note("ambiguous_person", field, given, candidates));
            None
        }
    }
}

/// What `named` sets outright, with ids: the fields it gives, its template, and the plan when it
/// lists one. The changes to what is there (people put on milestones, single milestones, people
/// at the client, parts cleared) are `super::change`'s.
pub(super) fn resolve(
    named: &NamedDraft,
    people: &[Staff],
    templates: &[db::templates::Template],
    notes: &mut Vec<ResolveNote>,
) -> ProjectDraft {
    for key in named.other.keys() {
        notes.push(note("unknown_field", key.clone(), key, vec![]));
    }

    // The template.
    let template_id = match named.template.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(t) if says_usual(t) => None,
        Some(t)
            if ["none", "no template", "empty", "start empty"]
                .contains(&t.to_lowercase().as_str()) =>
        {
            Some(None)
        }
        Some(t) => {
            let want = t.to_lowercase();
            let exact: Vec<_> = templates
                .iter()
                .filter(|x| x.name.to_lowercase() == want)
                .collect();
            let near: Vec<_> = if exact.is_empty() {
                templates
                    .iter()
                    .filter(|x| {
                        let have = x.name.to_lowercase();
                        have.contains(&want) || want.contains(&have)
                    })
                    .collect()
            } else {
                exact
            };
            match near.as_slice() {
                [one] => Some(Some(one.id.as_uuid())),
                [] => {
                    notes.push(note("unknown_template", "template", t, vec![]));
                    None
                }
                many => {
                    notes.push(note(
                        "ambiguous_template",
                        "template",
                        t,
                        many.iter().map(|x| x.name.clone()).collect(),
                    ));
                    None
                }
            }
        }
    };

    // Bounded before anything is looked up: the rest is left out, and said.
    let max_people = crate::routes::milestones::MAX_ASSIGNEES;
    let too_many = |len: usize, max: usize, field: &str, notes: &mut Vec<ResolveNote>| {
        if len > max {
            notes.push(note("too_many", field, &len.to_string(), vec![]));
        }
    };
    if let Some(ms) = &named.milestones {
        too_many(ms.len(), super::MAX_MILESTONES, "milestones", notes);
        for (i, m) in ms.iter().take(super::MAX_MILESTONES).enumerate() {
            too_many(
                m.people.len(),
                max_people,
                &format!("milestones[{i}].people"),
                notes,
            );
        }
    }

    // The person's own milestones, when they listed them.
    let milestones: Option<Vec<DraftMilestone>> = named.milestones.as_ref().map(|ms| {
        ms.iter()
            .take(super::MAX_MILESTONES)
            .enumerate()
            .map(|(i, m)| DraftMilestone {
                name: m.name.trim().to_string(),
                kind: kind_of(m.kind.as_deref(), &m.name),
                start: day(m.start.as_deref(), format!("milestones[{i}].start"), notes),
                end: day(m.end.as_deref(), format!("milestones[{i}].end"), notes),
                length_days: m.length_days,
                people: m
                    .people
                    .iter()
                    .take(max_people)
                    .enumerate()
                    .filter_map(|(j, p)| {
                        find_person(people, p, format!("milestones[{i}].people[{j}]"), notes)
                    })
                    .collect(),
            })
            .collect()
    });
    let delivery_date = day(
        named.delivery_date.as_deref(),
        "delivery_date".into(),
        notes,
    );
    // Changes to what is there: `super::change` makes them.
    let assignments = Vec::new();
    let client_people = Vec::new();

    ProjectDraft {
        company: named
            .company
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(|c| DraftCompany {
                name: Some(c.to_string()),
                ..DraftCompany::default()
            }),
        name: named.name.clone().filter(|n| !n.trim().is_empty()),
        delivery_date,
        code: None,
        template_id,
        milestones,
        assignments,
        client_people,
        round_limit: named.round_limit,
        round_mode: named.round_mode.clone(),
        feedback_send_mode: named.feedback_send_mode.clone(),
        job_type: named.job_type.clone(),
        share_by: named.share_by.clone(),
        qc_required: named.qc_required,
        brief_note: named.brief_note.clone(),
        helper_draft_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staff(name: &str) -> Staff {
        Staff {
            id: Uuid::now_v7(),
            name: name.into(),
            role_name: None,
            admin: false,
            freelancer: false,
            access_ends_on: None,
        }
    }

    #[test]
    fn a_first_name_finds_one_person_and_two_are_ambiguous() {
        let people = vec![staff("Asha Rao"), staff("Neha Kapoor"), staff("Neha Singh")];
        assert_eq!(person(&people, "asha").unwrap().unwrap().name, "Asha Rao");
        assert_eq!(
            person(&people, "Neha Singh").unwrap().unwrap().name,
            "Neha Singh"
        );
        assert_eq!(
            person(&people, "Neha").unwrap_err(),
            vec!["Neha Kapoor".to_string(), "Neha Singh".to_string()]
        );
        assert!(person(&people, "Riya").unwrap().is_none());
    }

    #[test]
    fn a_contact_counts_only_as_the_person_typed_it() {
        let said = "Riya Shah is the lead, Riya@Kestrel.example, or call 98765 43210.";
        assert!(typed("riya@kestrel.example", said));
        assert!(!typed("riya.shah@kestrel.example", said));
        assert!(typed("+91 98765 43210", said));
        assert!(typed("9876543210", said));
        assert!(!typed("+91 98765 43211", said));
        assert!(!typed("98765", said));
        assert!(!typed("", said));
        assert!(typed("+91 (98765) 43210", "her number is 098765-43210"));
        // Two numbers are two numbers, and an address is whole.
        assert!(!typed("+91 12345 67890", "call 98765 43210, or 12345 678"));
        assert!(typed("+91 12345 67890", "98765 43210 / 12345 67890"));
        assert!(!typed("43210123", "98765 43210 / 12345 67890"));
        assert!(!typed("a@b.co", "write to a@b.com"));
        assert!(!typed("riya@x.example", "write to mariya@x.example."));
        assert!(typed("riya@x.example", "write to <Riya@X.example>."));
    }

    #[test]
    fn a_kind_is_guessed_from_the_name_when_not_given() {
        assert_eq!(kind_of(None, "Final delivery"), MilestoneKind::Delivery);
        assert_eq!(kind_of(None, "Layout review"), MilestoneKind::Review);
        assert_eq!(kind_of(None, "Modelling"), MilestoneKind::Internal);
        assert_eq!(kind_of(None, "Pre-delivery check"), MilestoneKind::Internal);
        assert_eq!(kind_of(Some("Review"), "Modelling"), MilestoneKind::Review);
    }
}
