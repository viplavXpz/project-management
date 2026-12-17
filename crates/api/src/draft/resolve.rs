//! A draft given by names, as the helper's model writes it, turned into a [`ProjectDraft`] with
//! ids: as the person (RLS), so only the templates, studio people and roles they see can match.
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
use sqlx::PgConnection;
use uuid::Uuid;

use super::{DraftClientPerson, DraftCompany, DraftMilestone, ProjectDraft, Staff, staff};

/// The draft as the model gives it: everything by name, every field optional.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct NamedDraft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<String>,
    /// A template's name; `none` for no template; left out for the studio's usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// The person's own milestones, when they listed them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub milestones: Option<Vec<NamedMilestone>>,
    /// People on the template's (or the listed) milestones, by milestone name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assignments: Vec<NamedAssignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub client_people: Vec<NamedClientPerson>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round_limit: Option<i32>,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveNote {
    /// `unknown_person`, `ambiguous_person`, `unknown_template`, `ambiguous_template`,
    /// `unknown_milestone`, `invalid_date`, `contact_missing`, `unknown_role`, `unknown_field`.
    pub code: String,
    /// Where in the named draft: `milestones[1].people[0]`, `assignments[0].milestone`, ...
    pub field: String,
    /// The name that was given.
    pub given: String,
    /// The names it could be, for `ambiguous_*`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

/// The draft with ids, and what could not be used.
#[derive(Debug, Clone, Serialize)]
pub struct Resolved {
    pub draft: ProjectDraft,
    pub notes: Vec<ResolveNote>,
}

fn note(code: &str, field: impl Into<String>, given: &str, candidates: Vec<String>) -> ResolveNote {
    ResolveNote {
        code: code.into(),
        field: field.into(),
        given: given.into(),
        candidates,
    }
}

/// Lower case words.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == '.' || c == ',')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// The one studio person `given` names: the whole name (any case), else everyone whose name
/// holds every word given ("Asha" is Asha Rao). `Err` with the candidates when more than one.
fn person<'a>(people: &'a [Staff], given: &str) -> Result<Option<&'a Staff>, Vec<String>> {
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

fn kind_of(kind: Option<&str>, name: &str) -> MilestoneKind {
    if let Some(k) = kind.and_then(|k| MilestoneKind::parse(&k.trim().to_lowercase())) {
        return k;
    }
    let n = name.to_lowercase();
    if n.contains("deliver") {
        MilestoneKind::Delivery
    } else if n.contains("review") || n.contains("feedback") || n.contains("approval") {
        MilestoneKind::Review
    } else {
        MilestoneKind::Internal
    }
}

fn day(raw: Option<&str>, field: String, notes: &mut Vec<ResolveNote>) -> Option<NaiveDate> {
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

/// Turn `named` into a draft with ids, as the person on `today` sees the studio.
pub async fn resolve(
    c: &mut PgConnection,
    named: &NamedDraft,
    today: NaiveDate,
) -> Result<Resolved, sqlx::Error> {
    let mut notes = Vec::new();
    for key in named.other.keys() {
        notes.push(note("unknown_field", key.clone(), key, vec![]));
    }
    let people = staff(c, today).await?;
    let templates = db::templates::list(c).await?;

    // The template.
    let mut template_items = None;
    let template_id = match named.template.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(t)
            if ["usual", "default", "the usual", "usual template"]
                .contains(&t.to_lowercase().as_str()) =>
        {
            None
        }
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
                [one] => {
                    template_items = Some(one.items.clone());
                    Some(Some(one.id.as_uuid()))
                }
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

    let find = |given: &str, field: String, notes: &mut Vec<ResolveNote>| -> Option<Uuid> {
        match person(&people, given) {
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
    };

    // The milestones: the person's own, else the template's when someone is put on them.
    let mut milestones: Option<Vec<DraftMilestone>> = named.milestones.as_ref().map(|ms| {
        ms.iter()
            .enumerate()
            .map(|(i, m)| DraftMilestone {
                name: m.name.trim().to_string(),
                kind: kind_of(m.kind.as_deref(), &m.name),
                start: day(
                    m.start.as_deref(),
                    format!("milestones[{i}].start"),
                    &mut notes,
                ),
                end: day(m.end.as_deref(), format!("milestones[{i}].end"), &mut notes),
                length_days: m.length_days,
                people: m
                    .people
                    .iter()
                    .enumerate()
                    .filter_map(|(j, p)| {
                        find(p, format!("milestones[{i}].people[{j}]"), &mut notes)
                    })
                    .collect(),
            })
            .collect()
    });
    let mut template_id = template_id;
    if milestones.is_none() && !named.assignments.is_empty() {
        let from = match (&template_items, template_id) {
            (Some(_), _) | (None, Some(_)) => None,
            // The usual template, as the evaluation would choose it.
            (None, None) => templates
                .iter()
                .filter(|t| t.last_used_at.is_some())
                .max_by_key(|t| t.last_used_at)
                .or(templates.first())
                .map(|t| (t.id.as_uuid(), t.items.clone())),
        };
        if let Some((id, items)) = from {
            template_id = Some(Some(id));
            template_items = Some(items);
        }
        if let Some(items) = &template_items {
            milestones = Some(
                items
                    .iter()
                    .map(|i| DraftMilestone {
                        name: i.name.clone(),
                        kind: i.kind,
                        start: None,
                        end: None,
                        length_days: i.length_days,
                        people: Vec::new(),
                    })
                    .collect(),
            );
        }
    }
    for (a, assignment) in named.assignments.iter().enumerate() {
        let want = assignment.milestone.trim().to_lowercase();
        let target = milestones.as_mut().and_then(|ms| {
            let exact = ms.iter().position(|m| m.name.to_lowercase() == want);
            exact.or_else(|| {
                let near: Vec<usize> = ms
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| {
                        let have = m.name.to_lowercase();
                        have.contains(&want) || want.contains(&have)
                    })
                    .map(|(i, _)| i)
                    .collect();
                (near.len() == 1).then(|| near[0])
            })
        });
        let Some(i) = target else {
            notes.push(note(
                "unknown_milestone",
                format!("assignments[{a}].milestone"),
                &assignment.milestone,
                milestones
                    .as_ref()
                    .map(|ms| ms.iter().map(|m| m.name.clone()).collect())
                    .unwrap_or_default(),
            ));
            continue;
        };
        for (j, p) in assignment.people.iter().enumerate() {
            if let Some(id) = find(p, format!("assignments[{a}].people[{j}]"), &mut notes)
                && let Some(ms) = milestones.as_mut()
                && !ms[i].people.contains(&id)
            {
                ms[i].people.push(id);
            }
        }
    }

    // Client people: only those with a contact the person typed.
    let roles: Vec<(Uuid, String)> =
        sqlx::query_as("select id, name from app.roles where side = 'client' order by name, id")
            .fetch_all(&mut *c)
            .await?;
    let mut client_people = Vec::new();
    for (i, cp) in named.client_people.iter().enumerate() {
        let Some(contact) = cp
            .contact
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        else {
            notes.push(note(
                "contact_missing",
                format!("client_people[{i}].contact"),
                &cp.name,
                vec![],
            ));
            continue;
        };
        let role_id = match cp.role.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
            None => None,
            Some(r) => {
                let found = roles.iter().find(|(_, n)| n.eq_ignore_ascii_case(r));
                if found.is_none() {
                    notes.push(note(
                        "unknown_role",
                        format!("client_people[{i}].role"),
                        r,
                        roles.iter().map(|(_, n)| n.clone()).collect(),
                    ));
                }
                found.map(|(id, _)| *id)
            }
        };
        client_people.push(DraftClientPerson {
            name: cp.name.trim().to_string(),
            contact: contact.to_string(),
            role_id,
        });
    }

    let delivery_date = day(
        named.delivery_date.as_deref(),
        "delivery_date".into(),
        &mut notes,
    );
    let draft = ProjectDraft {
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
        client_people,
        round_limit: named.round_limit,
        feedback_send_mode: named.feedback_send_mode.clone(),
        job_type: named.job_type.clone(),
        share_by: named.share_by.clone(),
        qc_required: named.qc_required,
        brief_note: named.brief_note.clone(),
    };
    Ok(Resolved { draft, notes })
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
    fn a_kind_is_guessed_from_the_name_when_not_given() {
        assert_eq!(kind_of(None, "Final delivery"), MilestoneKind::Delivery);
        assert_eq!(kind_of(None, "Layout review"), MilestoneKind::Review);
        assert_eq!(kind_of(None, "Modelling"), MilestoneKind::Internal);
        assert_eq!(kind_of(Some("Review"), "Modelling"), MilestoneKind::Review);
    }
}
