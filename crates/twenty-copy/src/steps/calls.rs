//! Calls from the browser-calling object, each with a timeline entry.

use serde_json::{Value, json};
use uuid::Uuid;

use super::Ctx;
use super::notes::{TIMELINE, ts};
use crate::Result;
use crate::engine::{self, Fields, Outcome, Spec};
use crate::plan::{self, Members};
use crate::report::StepReport;
use crate::sink::BATCH;

pub const SPEC: Spec = Spec {
    table: "sales_calls",
    kind: "sales_calls",
    insert: true,
};

struct Row {
    twenty_id: String,
    fields: Fields,
    entry: Option<Fields>,
}

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("calls") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let wins = ctx.opts.twenty_wins;
    let mut r = StepReport::new("calls");
    let Some(calls) = &ctx.snap.calls else {
        r.note("this backup has no call table");
        ctx.report.steps.push(r);
        return Ok(());
    };
    let members = Members::new(&ctx.snap);
    let mut rows: Vec<Row> = Vec::new();
    for c in calls {
        r.read += 1;
        if c.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        let rep = c
            .rep_member
            .and_then(|m| members.email(m))
            .and_then(|e| ctx.look.reps.get(e).or_else(|| ctx.look.users.get(e)))
            .copied();
        let out = c.direction != "IN";
        if out && rep.is_none() {
            r.skip("outgoing call by someone with no account here");
            continue;
        }
        let Some(number) = plan::call_number(c) else {
            r.skip("call has no number");
            continue;
        };
        let person = c.person.and_then(|p| ctx.look.people.get(&p)).copied();
        let result = plan::call_result(c.status.as_deref());
        let started = c.started_at.unwrap_or(c.created_at);
        let ai = (c.ai_summary.is_some() || c.ai_key_facts.is_some() || c.ai_suggested_status.is_some())
            .then(|| json!({ "summary": c.ai_summary, "key_facts": c.ai_key_facts, "status": c.ai_suggested_status }));
        let mut f = Fields::new();
        f.insert("person_id".into(), person.map_or(Value::Null, |p| json!(p)));
        f.insert("rep_id".into(), rep.map_or(Value::Null, |p| json!(p)));
        f.insert("direction".into(), json!(if out { "out" } else { "in" }));
        f.insert("source".into(), json!("browser"));
        f.insert("number_e164".into(), json!(number));
        f.insert("result".into(), result.map_or(Value::Null, |x| json!(x)));
        f.insert("started_at".into(), json!(ts(started)));
        f.insert(
            "answered_at".into(),
            c.answered_at.map_or(Value::Null, |d| json!(ts(d))),
        );
        f.insert(
            "ended_at".into(),
            c.ended_at.map_or(Value::Null, |d| json!(ts(d))),
        );
        f.insert(
            "duration_s".into(),
            c.duration_s.map_or(Value::Null, |d| json!(d)),
        );
        f.insert("talk_s".into(), c.talk_s.map_or(Value::Null, |d| json!(d)));
        f.insert("provider".into(), json!("exotel"));
        f.insert(
            "provider_call_id".into(),
            c.sid.as_ref().map_or(Value::Null, |s| json!(s)),
        );
        f.insert(
            "wrapped_up_at".into(),
            c.wrapped_up_at.map_or(Value::Null, |d| json!(ts(d))),
        );
        f.insert(
            "transcript".into(),
            c.transcript.as_ref().map_or(Value::Null, |t| json!(t)),
        );
        f.insert("ai_suggestion".into(), ai.unwrap_or(Value::Null));
        let entry = person.map(|p| {
            let mut e = Fields::new();
            e.insert("person_id".into(), json!(p));
            e.insert("at".into(), json!(ts(started)));
            e.insert("actor_id".into(), rep.map_or(Value::Null, |p| json!(p)));
            e.insert("kind".into(), json!("call"));
            e.insert("summary".into(), json!(plan::call_summary(c, result)));
            e.insert(
                "data".into(),
                json!({ "from": "twenty", "result": result, "duration_s": c.duration_s }),
            );
            e
        });
        if c.has_recording {
            r.note("has a recording (copied by the files step, not here)");
        }
        rows.push(Row {
            twenty_id: c.id.to_string(),
            fields: f,
            entry,
        });
    }

    for batch in rows.chunks(BATCH) {
        let outcomes = ctx
            .sink
            .run(async |conn| {
                let mut out = Vec::with_capacity(batch.len());
                for row in batch {
                    let o =
                        engine::apply(conn, studio, now, wins, SPEC, &row.twenty_id, &row.fields)
                            .await?;
                    let mut entry_created = false;
                    if let (Some(e), Some(call_id)) = (&row.entry, o.id()) {
                        let mut e = e.clone();
                        e.insert("ref_id".into(), json!(call_id));
                        let tid = format!("call:{}", row.twenty_id);
                        let eo = engine::apply(conn, studio, now, wins, TIMELINE, &tid, &e).await?;
                        entry_created = matches!(eo, Outcome::Created(_));
                    }
                    out.push((o, entry_created));
                }
                Ok(out)
            })
            .await?;
        for (o, entry) in outcomes {
            match o {
                Outcome::Created(_) => r.created += 1,
                Outcome::Updated(_) => r.updated += 1,
                Outcome::Unchanged(_) => r.unchanged += 1,
                Outcome::Missing => {}
            }
            if entry {
                r.note("timeline entries written");
            }
        }
    }
    let _: Option<Uuid> = None;
    ctx.report.steps.push(r);
    Ok(())
}
