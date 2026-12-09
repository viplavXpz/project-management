//! WhatsApp messages (design §10.1): each becomes a row in lane D's `sales_wa_messages`,
//! keyed by its Twenty id, so a re-run adds none twice.

use serde_json::{Value, json};

use super::Ctx;
use super::notes::ts;
use crate::Result;
use crate::engine::{self, Fields, Outcome, Spec};
use crate::report::StepReport;
use crate::sink::BATCH;

pub const SPEC: Spec = Spec {
    table: "sales_wa_messages",
    kind: "sales_wa_messages",
    insert: true,
};

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("whatsapp") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let wins = ctx.opts.twenty_wins;
    let mut r = StepReport::new("whatsapp");
    let mut rows: Vec<(String, Fields)> = Vec::new();
    for m in &ctx.snap.whatsapp {
        r.read += 1;
        if m.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        let Some(person) = m.person.and_then(|p| ctx.look.people.get(&p)) else {
            r.skip("person not copied");
            continue;
        };
        let out = m.direction != "IN";
        let status = match m.status.as_str() {
            "QUEUED" => "queued",
            "DELIVERED" => "delivered",
            "READ" => "read",
            "FAILED" => "failed",
            _ => "sent",
        };
        let mut f = Fields::new();
        f.insert("person_id".into(), json!(person));
        f.insert("direction".into(), json!(if out { "out" } else { "in" }));
        f.insert("body".into(), json!(m.body));
        f.insert(
            "template".into(),
            m.template.as_ref().map_or(Value::Null, |t| json!(t)),
        );
        f.insert(
            "wa_message_id".into(),
            m.wa_id.as_ref().map_or(Value::Null, |t| json!(t)),
        );
        f.insert("status".into(), json!(status));
        f.insert(
            "error".into(),
            m.error.as_ref().map_or(Value::Null, |t| json!(t)),
        );
        f.insert("at".into(), json!(ts(m.at)));
        rows.push((m.id.to_string(), f));
    }
    for batch in rows.chunks(BATCH) {
        let outcomes = ctx
            .sink
            .run(async |conn| {
                let mut out = Vec::with_capacity(batch.len());
                for (tid, f) in batch {
                    out.push(engine::apply(conn, studio, now, wins, SPEC, tid, f).await?);
                }
                Ok(out)
            })
            .await?;
        for o in outcomes {
            match o {
                Outcome::Created(_) => r.created += 1,
                Outcome::Updated(_) => r.updated += 1,
                Outcome::Unchanged(_) => r.unchanged += 1,
                Outcome::Missing => {}
            }
        }
    }
    ctx.report.steps.push(r);
    Ok(())
}
