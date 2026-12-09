//! History: notes (one per person they are attached to), the person's whole "SDR Remarks"
//! text once, and notes on a company alone (added to the company's notes).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;
use uuid::Uuid;

use super::Ctx;
use crate::Result;
use crate::engine::{self, Fields, Outcome, Spec};
use crate::plan::{self, Members};
use crate::report::StepReport;
use crate::sink::BATCH;

pub const TIMELINE: Spec = Spec {
    table: "sales_timeline",
    kind: "sales_timeline",
    insert: true,
};
pub const COMPANY_NOTES: Spec = Spec {
    table: "sales_companies",
    kind: "company_notes",
    insert: false,
};

pub fn ts(d: chrono::DateTime<chrono::Utc>) -> String {
    d.to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
}

/// A note entry on the timeline.
pub fn entry(
    person: Uuid,
    at: chrono::DateTime<chrono::Utc>,
    actor: Option<Uuid>,
    summary: &str,
) -> Fields {
    let mut f = Fields::new();
    f.insert("person_id".into(), json!(person));
    f.insert("at".into(), json!(ts(at)));
    f.insert(
        "actor_id".into(),
        actor.map_or(serde_json::Value::Null, |a| json!(a)),
    );
    f.insert("kind".into(), json!("note"));
    f.insert("summary".into(), json!(summary));
    f.insert("data".into(), json!({ "from": "twenty" }));
    f
}

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("notes") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let wins = ctx.opts.twenty_wins;
    let members = Members::new(&ctx.snap);

    let mut notes = StepReport::new("notes");
    let mut remarks = StepReport::new("remarks");
    let mut company_notes = StepReport::new("company_notes");
    let mut rows: Vec<(String, Fields)> = Vec::new();
    // company twenty id -> (at, note id, text)
    let mut for_company: BTreeMap<Uuid, Vec<(chrono::DateTime<chrono::Utc>, Uuid, String)>> =
        BTreeMap::new();

    for n in &ctx.snap.notes {
        notes.read += 1;
        if n.deleted {
            notes.skip("deleted in Twenty");
            continue;
        }
        let Some(plan) = plan::plan_note(n) else {
            notes.skip("note has no text");
            continue;
        };
        if plan.dated_title {
            notes.note("date taken from the note's title");
        }
        let actor = n
            .author
            .and_then(|a| members.email(a))
            .and_then(|e| ctx.look.users.get(e))
            .copied();
        let targets: BTreeSet<Uuid> = n.people.iter().copied().collect();
        let mapped: Vec<Uuid> = targets
            .iter()
            .filter_map(|t| ctx.look.people.get(t).map(|_| *t))
            .collect();
        if !mapped.is_empty() {
            if mapped.len() > 1 {
                notes.note("note attached to several people, copied to each");
            }
            for t in mapped {
                let person = ctx.look.people[&t];
                rows.push((
                    format!("note:{}:{}", n.id, t),
                    entry(person, plan.at, actor, &plan.text),
                ));
            }
            continue;
        }
        let companies: BTreeSet<Uuid> = n
            .companies
            .iter()
            .copied()
            .filter(|c| ctx.look.companies.contains_key(c))
            .collect();
        if companies.is_empty() {
            notes.skip("no copied person or company to attach to");
            continue;
        }
        for c in companies {
            for_company
                .entry(c)
                .or_default()
                .push((n.created_at, n.id, plan.text.clone()));
        }
        notes.note("note on a company only, added to the company's notes");
    }

    // The whole SDR remarks text, once per person.
    for p in ctx.snap.people.iter().filter(|p| !p.deleted) {
        let Some(text) = &p.sdr_remarks else { continue };
        remarks.read += 1;
        let Some(person) = ctx.look.people.get(&p.id) else {
            remarks.skip("person not copied");
            continue;
        };
        let summary = format!("{}\n\n{}", plan::REMARKS_HEADING, text);
        rows.push((
            format!("remarks:{}", p.id),
            entry(*person, p.created_at, None, &summary),
        ));
    }

    // Split the rows into their two reports by key.
    for batch in rows.chunks(BATCH) {
        let outcomes = ctx
            .sink
            .run(async |conn| {
                let mut out = Vec::with_capacity(batch.len());
                for (tid, f) in batch {
                    out.push((
                        tid.starts_with("remarks:"),
                        engine::apply(conn, studio, now, wins, TIMELINE, tid, f).await?,
                    ));
                }
                Ok(out)
            })
            .await?;
        for (is_remark, o) in outcomes {
            let r = if is_remark { &mut remarks } else { &mut notes };
            match o {
                Outcome::Created(_) => r.created += 1,
                Outcome::Updated(_) => r.updated += 1,
                Outcome::Unchanged(_) => r.unchanged += 1,
                Outcome::Missing => {}
            }
        }
    }

    // Notes on a company only: one text per company, newest last.
    let company_rows: Vec<(String, Fields)> = for_company
        .into_iter()
        .map(|(c, mut items)| {
            items.sort();
            let text = items
                .iter()
                .map(|(at, _, t)| format!("{}: {}", plan::day_label(*at), t))
                .collect::<Vec<_>>()
                .join("\n\n");
            let mut f = Fields::new();
            f.insert("notes".into(), json!(text));
            company_notes.read += items.len() as u64;
            (c.to_string(), f)
        })
        .collect();
    for batch in company_rows.chunks(BATCH) {
        let outcomes = ctx
            .sink
            .run(async |conn| {
                let mut out = Vec::with_capacity(batch.len());
                for (tid, f) in batch {
                    out.push(engine::apply(conn, studio, now, wins, COMPANY_NOTES, tid, f).await?);
                }
                Ok(out)
            })
            .await?;
        for o in outcomes {
            match o {
                Outcome::Updated(_) => company_notes.updated += 1,
                Outcome::Unchanged(_) => company_notes.unchanged += 1,
                Outcome::Created(_) => company_notes.created += 1,
                Outcome::Missing => company_notes.skip("company not copied"),
            }
        }
    }

    ctx.report.steps.push(notes);
    ctx.report.steps.push(remarks);
    ctx.report.steps.push(company_notes);
    Ok(())
}
