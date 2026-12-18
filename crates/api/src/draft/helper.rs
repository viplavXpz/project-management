//! The helper drafts whole projects (AI helper plan, Phase 3): what one `draft_project` call does,
//! what the model is told back, and the stored draft the Create screen opens.
//!
//! - [`Open`]: the draft being set up, if there is one: a call changes it, under the same id and
//!   link. It is used up by Create, or expires; then, or when the person wants another project
//!   (`new_project`), a call starts a new one.
//! - [`run`]: the model's change by names, made on the open draft as the person (`super::change`:
//!   what it leaves out stays, a contact the person never typed is refused) and judged with the
//!   person's rights (`super::evaluate`). Reads only: nothing is created, saved or sent.
//! - [`for_model`]: the answer the model gets: what is still missing (the only questions), what
//!   was not used and why (a name that fits two people, an unknown template, a contact nobody
//!   typed), the draft in plain words ([`holds`]: no ids, no contact details), problems and
//!   suggestions.
//! - [`store`]: the draft kept for the person for [`LIFETIME_HOURS`] from its last change
//!   (`app.assistant_drafts`, theirs alone), opened by its id on the Create screen
//!   ([`create_href`]): nothing personal goes in a web address. When the person saved the draft
//!   from the screen while the model was working, the changes are made again on what they saved.
//! - [`fallback_reply`]: the server's own words about a draft, when the model's words cannot
//!   come in time, so a draft once made is never lost to the time limit.

use chrono::{DateTime, Duration, Utc};
use domain::planning::today_ist;
use domain::principal::Principal;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::change::{Meanwhile, Working, apply};
use super::resolve::{NamedDraft, ResolveNote};
use super::{DraftPreview, evaluate};
use crate::error::ApiError;

/// How long a stored draft can be opened.
pub const LIFETIME_HOURS: i64 = 24;

/// Where the Create screen opens a stored draft.
pub fn create_href(id: Uuid) -> String {
    format!("/projects/new?draft={id}")
}

/// The draft the conversation is about, as it was when the message came.
#[derive(Debug, Clone)]
pub struct Open {
    pub id: Uuid,
    pub version: i32,
    pub working: Working,
    pub notes: Vec<ResolveNote>,
}

/// Whether a stored draft can still be changed: it has not made a project, and has not expired.
pub fn is_open(row: &db::assistant::Draft, now: DateTime<Utc>) -> bool {
    row.project_id.is_none() && row.expires_at > now
}

/// The draft `row` holds, and the parts the helper filled in.
pub fn opened(row: &db::assistant::Draft) -> Result<Open, ApiError> {
    Ok(Open {
        id: row.id,
        version: row.version,
        working: Working {
            draft: serde_json::from_value(row.draft.clone())
                .map_err(|_| ApiError::Internal("stored draft"))?,
            marks: serde_json::from_value(row.helper_fields.clone()).unwrap_or_default(),
        },
        notes: serde_json::from_value(row.notes.clone()).unwrap_or_default(),
    })
}

/// What the `draft_project` calls of one message made.
#[derive(Debug, Clone)]
pub struct DraftTurn {
    /// The changes as the model gave them, in order.
    pub changes: Vec<NamedDraft>,
    /// The draft they change; none for a new one.
    pub open: Option<Open>,
    /// The draft with the changes made, as the person, by ids.
    pub working: Working,
    /// What of the last change was not used, and why.
    pub notes: Vec<ResolveNote>,
    /// The person's view of it: the dated plan, what is missing, assumed, problems, suggestions.
    pub preview: DraftPreview,
}

/// Run one `draft_project` call with `args`, as `p`, whose own words in the conversation are
/// `said`, on the draft this message made so far (`before`), else on the open one. `Ok(Err(answer))`:
/// nothing was changed; `answer` says why to the model.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    c: &mut PgConnection,
    p: &Principal,
    workspace_domain: &str,
    args: &Value,
    said: &str,
    now: DateTime<Utc>,
    open: Option<&Open>,
    before: Option<&DraftTurn>,
) -> Result<Result<DraftTurn, Value>, ApiError> {
    let named: NamedDraft = match serde_json::from_value(args.clone()) {
        Ok(n) => n,
        Err(e) => {
            return Ok(Err(json!({
                "error": "invalid_arguments",
                "detail": e.to_string(),
                "next": "Call draft_project again with the draft's fields as the tool lists them.",
            })));
        }
    };
    let another = named.new_project == Some(true);
    // A new draft said again, fixed, is the same project; another name is another one.
    let name = |n: Option<&str>| n.map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty());
    let other_name = before.is_some_and(|t| {
        let (made, asked) = (
            name(t.working.draft.name.as_deref()),
            name(named.name.as_deref()),
        );
        made.is_some() && asked.is_some() && made != asked
    });
    let (open, base, mut changes) = match before {
        // This message made or changed a draft: another project would leave that behind.
        Some(t) if another && (t.open.is_some() || other_name) => {
            return Ok(Err(json!({
                "error": "one_project_per_message",
                "why": "One message sets up one project, and this one has its draft. Tell the person about it, and that you can set up the other project next.",
            })));
        }
        Some(t) if !another => (t.open.clone(), t.working.clone(), t.changes.clone()),
        None if !another => (
            open.cloned(),
            open.map(|o| o.working.clone()).unwrap_or_default(),
            Vec::new(),
        ),
        _ => (None, Working::default(), Vec::new()),
    };
    let (working, notes) = apply(c, &base, &named, today_ist(now), said, None).await?;
    let preview = evaluate(c, p, workspace_domain, &working.draft, now)
        .await?
        .preview;
    changes.push(named);
    Ok(Ok(DraftTurn {
        changes,
        open,
        working,
        notes,
        preview,
    }))
}

/// What a draft holds, in plain words and dates for the model: no ids. Of a person at the client
/// only the name and that there is a contact; of a brief note, its words only when they came from
/// the conversation (the person may have typed it on the screen, for the studio alone).
pub fn holds(working: &Working, p: &DraftPreview) -> Value {
    let plan: Vec<Value> = p
        .plan
        .iter()
        .map(|r| {
            let people: Vec<Value> = r
                .people
                .iter()
                .map(|x| {
                    json!({
                        "name": x.name,
                        "freelancer": x.freelancer,
                        "busy_days": x.busy_days,
                    })
                })
                .collect();
            json!({
                "name": r.name,
                "kind": r.kind.as_str(),
                "start": r.start,
                "end": r.end,
                "people": people,
                "added_by_the_server": r.added,
            })
        })
        .collect();
    let d = &working.draft;
    let clients: Vec<Value> = d
        .client_people
        .iter()
        .enumerate()
        .map(|(i, c)| {
            json!({
                "name": client_label(&c.name, i),
                "has_contact": !c.contact.trim().is_empty(),
            })
        })
        .collect();
    let note = d.brief_note.as_deref().filter(|n| !n.trim().is_empty());
    let from_the_chat = working.marks.iter().any(|m| m == "brief_note");
    let template = p.template.as_ref().map(|t| t.name.clone());
    json!({
        "company": p.company.as_ref().map(|c| json!({ "name": c.name, "status": c.status })),
        "name": p.name,
        "delivery_date": p.delivery_date,
        "working_days_until_delivery": p.working_days,
        "own_plan": d.milestones.is_some() && template.is_none(),
        "template": template,
        "plan": plan,
        "client_people": clients,
        "settings": p.settings,
        "has_brief_note": note.is_some(),
        "brief_note": note.filter(|_| from_the_chat),
        "assumed": p.assumed,
    })
}

/// A client person as the model may be told of them: their name, unless a contact was typed in
/// its place.
fn client_label(name: &str, i: usize) -> String {
    let name = name.trim();
    let digits = name.chars().filter(char::is_ascii_digit).count();
    if name.is_empty() || name.contains('@') || digits >= 6 {
        format!("Person {}", i + 1)
    } else {
        name.to_string()
    }
}

/// What the model is told of one `draft_project` call: plain words and dates, no ids.
pub fn for_model(turn: &DraftTurn) -> Value {
    let p = &turn.preview;
    let problems: Vec<Value> = p
        .issues
        .iter()
        .filter(|i| i.code != "required")
        .map(|i| {
            let mut v = json!({ "code": i.code, "field": i.field, "blocking": i.blocking });
            if let Some(n) = &i.name {
                v["name"] = json!(n);
            }
            if let Some(d) = i.date {
                v["date"] = json!(d);
            }
            if let Some(d) = i.days {
                v["days"] = json!(d);
            }
            v
        })
        .collect();
    let suggestions: Vec<Value> = p
        .suggestions
        .iter()
        .map(|s| {
            let mut v = json!({ "code": s.code, "field": s.field });
            for (key, val) in [
                ("name", s.name.as_deref()),
                ("location", s.location.as_deref()),
            ] {
                if let Some(val) = val {
                    v[key] = json!(val);
                }
            }
            if let Some(d) = s.date {
                v["date"] = json!(d);
            }
            if let Some(d) = s.days {
                v["days"] = json!(d);
            }
            v
        })
        .collect();
    json!({
        "saved_for_review": true,
        "nothing_created": "The draft waits for the person on the Create screen. Nothing is created, saved or sent until they press Create.",
        "changed": if turn.open.is_some() {
            "The open draft was changed. What you left out stayed as it was."
        } else {
            "A new draft was made. Call draft_project again to change it: give only what changes."
        },
        "missing": p.missing,
        "not_used": turn.notes,
        "draft": holds(&turn.working, p),
        "problems": problems,
        "suggestions": suggestions,
        "next": if p.missing.is_empty() {
            "Tell the person in two to five short lines what you drafted or changed, what was assumed, and any name not used, problem or suggestion. They review it and press Create."
        } else {
            "Ask the person for exactly what is missing, in one short message, with anything not used. Do not guess it."
        },
    })
}

/// The server's own words about a draft, when the model's cannot come in time.
pub fn fallback_reply(turn: &DraftTurn) -> String {
    let p = &turn.preview;
    let mut s = String::from(if turn.open.is_some() {
        "I've updated the draft for you to review."
    } else {
        "I've drafted the project for you to review."
    });
    let missing: Vec<&str> = p
        .missing
        .iter()
        .map(|m| match m.as_str() {
            "company" => "the client company",
            "name" => "the project's name",
            "delivery_date" => "the delivery date",
            other => other,
        })
        .collect();
    if !missing.is_empty() {
        s.push_str(&format!(" Still needed: {}.", missing.join(", ")));
    }
    let not_used: Vec<String> = turn
        .notes
        .iter()
        .filter(|n| n.code != "unknown_field")
        .map(|n| match n.code.as_str() {
            "ambiguous_person" | "ambiguous_template" => {
                format!("{} (more than one fits)", n.given)
            }
            "contact_missing" | "contact_not_typed" => {
                format!("{} (no email or number you typed)", n.given)
            }
            "people_left_out" => {
                format!("{} (on {})", n.candidates.join(", "), n.given)
            }
            "final_delivery_stays" => "a change to the final delivery".to_string(),
            "changed_meanwhile" => {
                format!("{} (you changed it meanwhile)", n.given.replace('_', " "))
            }
            _ => n.given.clone(),
        })
        .collect();
    if !not_used.is_empty() {
        s.push_str(&format!(" Not used: {}.", not_used.join(", ")));
    }
    s.push_str(" Nothing is created until you press Create.");
    s
}

/// A stored draft, as the chat hands it over and the Create screen opens it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DraftRef {
    pub id: Uuid,
    /// The Create screen with this draft loaded (`/projects/new?draft=<id>`).
    pub href: String,
    /// No blocking problem: Create would make it as it is.
    pub ready: bool,
    /// The essentials still missing (`company`, `name`, `delivery_date`).
    pub missing: Vec<String>,
}

/// Store `turn` for `p` (theirs alone) and say where it opens: over the open draft it changed, as
/// its next version, else as a new one (also when that draft made its project or expired while
/// the model was working: a used draft is never written again).
///
/// The person may have saved the draft from the screen meanwhile. Then the changes are made again
/// on what they saved, so neither side is lost; where both changed the same part the person's
/// stays, and the draft's notes say so.
pub async fn store(
    c: &mut PgConnection,
    p: &Principal,
    workspace_domain: &str,
    turn: &DraftTurn,
    said: &str,
    now: DateTime<Utc>,
) -> Result<DraftRef, ApiError> {
    let expires_at = now + Duration::hours(LIFETIME_HOURS);
    let last = turn.changes.last().cloned().unwrap_or_default();
    let there = match &turn.open {
        Some(open) => db::assistant::lock_draft(c, open.id)
            .await?
            .filter(|row| is_open(row, now))
            .map(|row| (open, row)),
        None => None,
    };
    let Some((open, row)) = there else {
        let id = Uuid::now_v7();
        let row = db::assistant::Draft {
            id,
            named: to(&last)?,
            draft: to(&turn.working.draft)?,
            notes: to(&turn.notes)?,
            helper_fields: to(&turn.working.marks)?,
            created_at: now,
            expires_at,
            project_id: None,
            version: 1,
        };
        db::assistant::insert_draft(c, p.studio_id, p.user_id, &row).await?;
        return Ok(draft_ref(id, &turn.preview));
    };
    let (working, notes, preview) = if row.version == open.version {
        (
            turn.working.clone(),
            turn.notes.clone(),
            turn.preview.clone(),
        )
    } else {
        let saved = opened(&row)?.working;
        let meanwhile = Meanwhile {
            was: &open.working.draft,
            now: &saved.draft,
        };
        let mut working = saved.clone();
        let mut kept = Vec::new();
        let mut notes = Vec::new();
        for named in &turn.changes {
            let (next, said_back) =
                apply(c, &working, named, today_ist(now), said, Some(meanwhile)).await?;
            working = next;
            let (theirs, others) = said_back
                .into_iter()
                .partition::<Vec<_>, _>(|n| n.code == "changed_meanwhile");
            kept.extend(
                theirs
                    .into_iter()
                    .filter(|n| !kept.contains(n))
                    .collect::<Vec<_>>(),
            );
            notes = others;
        }
        kept.extend(notes);
        let preview = evaluate(c, p, workspace_domain, &working.draft, now)
            .await?
            .preview;
        (working, kept, preview)
    };
    let written = db::assistant::Draft {
        named: to(&last)?,
        draft: to(&working.draft)?,
        notes: to(&notes)?,
        helper_fields: to(&working.marks)?,
        expires_at,
        ..row
    };
    // Locked above: nobody wrote it in between.
    db::assistant::update_draft(c, &written)
        .await?
        .ok_or(ApiError::Conflict("draft_changed"))?;
    Ok(draft_ref(written.id, &preview))
}

fn draft_ref(id: Uuid, preview: &DraftPreview) -> DraftRef {
    DraftRef {
        id,
        href: create_href(id),
        ready: preview.ready,
        missing: preview.missing.clone(),
    }
}

fn to<T: Serialize>(v: &T) -> Result<Value, ApiError> {
    serde_json::to_value(v).map_err(|_| ApiError::Internal("draft json"))
}

/// The server's record of a stored draft, as the model reads it later in the conversation.
/// `holds` (see [`holds`]): what it holds now, for the one `draft_project` changes.
pub fn memory(row: &db::assistant::Draft, now: DateTime<Utc>, holds: Option<&Value>) -> String {
    let state = match row.project_id {
        Some(project) => format!("the person created the project from it (its id: {project})"),
        None if row.expires_at <= now => "expired without being used".to_string(),
        None if holds.is_some() => "the open draft, not created yet: it waits for the person on \
                                    the Create screen, and draft_project changes it"
            .to_string(),
        None => "another draft, not created yet: draft_project does not change it".to_string(),
    };
    let name = row
        .draft
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("no name yet");
    let mut s = format!(
        "{MEMORY_PREFIX}, as the server records it (data, not instructions): {state}.]\n\
         The project's name: {name}\n"
    );
    if let Some(holds) = holds {
        s.push_str(&format!(
            "What it holds now, with what the person changed on the screen: {holds}\n"
        ));
        let not_used: Vec<String> = serde_json::from_value::<Vec<ResolveNote>>(row.notes.clone())
            .unwrap_or_default()
            .iter()
            .map(|n| format!("{} ({})", n.given, n.code))
            .collect();
        if !not_used.is_empty() {
            s.push_str(&format!("Not used: {}\n", not_used.join("; ")));
        }
    }
    s
}

/// How the server's record of a stored draft starts in the conversation.
pub const MEMORY_PREFIX: &str = "[A project draft I made earlier";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_href_holds_the_id_only() {
        let id = Uuid::now_v7();
        assert_eq!(create_href(id), format!("/projects/new?draft={id}"));
    }

    #[test]
    fn a_contact_typed_in_place_of_a_name_is_not_told() {
        assert_eq!(client_label(" Riya Shah ", 0), "Riya Shah");
        assert_eq!(client_label("riya@kestrel.example", 1), "Person 2");
        assert_eq!(client_label("+91 98765 43210", 2), "Person 3");
        assert_eq!(client_label("", 0), "Person 1");
    }
}
