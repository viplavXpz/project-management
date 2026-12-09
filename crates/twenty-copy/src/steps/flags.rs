//! Opt-outs and email blocks. Flags are only ever switched on by the copy: a flag a rep set
//! in the portal is never switched off. Twenty has no "do not contact" field, so that flag
//! stays as it is.

use std::collections::HashMap;

use uuid::Uuid;

use super::Ctx;
use crate::Result;
use crate::plan;
use crate::report::StepReport;
use crate::sink::BATCH;

#[derive(Default, Clone, Copy)]
struct Flags {
    whatsapp_opt_out: bool,
    email_opt_out: bool,
    email_bounced: bool,
}

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("flags") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let mut r = StepReport::new("flags");
    let mut want: HashMap<Uuid, Flags> = HashMap::new();

    let mut by_email: HashMap<String, Vec<Uuid>> = HashMap::new();
    for p in ctx.snap.people.iter().filter(|p| !p.deleted) {
        let Some(portal) = ctx.look.people.get(&p.id) else {
            continue;
        };
        if let Some(e) = &p.email {
            by_email.entry(e.to_lowercase()).or_default().push(*portal);
        }
        let f = Flags {
            whatsapp_opt_out: p.opt_out_whatsapp,
            email_opt_out: p.campaign_unsubscribed_at.is_some(),
            email_bounced: p.campaign_bounced_at.is_some(),
        };
        if f.whatsapp_opt_out || f.email_opt_out || f.email_bounced {
            r.read += 1;
            want.insert(*portal, f);
        }
    }
    for s in &ctx.snap.suppressions {
        r.read += 1;
        if s.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        let Some(people) = by_email.get(&s.email) else {
            r.skip("no person with this email");
            continue;
        };
        let (opt_out, bounced) = plan::suppression_flags(&s.reason);
        for person in people {
            let f = want.entry(*person).or_default();
            f.email_opt_out |= opt_out;
            f.email_bounced |= bounced;
        }
    }

    let items: Vec<(Uuid, Flags)> = want.into_iter().collect();
    for batch in items.chunks(BATCH) {
        let changed = ctx
            .sink
            .run(async |c| {
                let mut changed = 0u64;
                for (person, f) in batch {
                    changed += sqlx::query(
                        "update app.sales_people set \
                            whatsapp_opt_out = whatsapp_opt_out or $2, \
                            email_opt_out = email_opt_out or $3, \
                            email_bounced = email_bounced or $4 \
                         where id = $1 and studio_id = $5 and \
                            ((not whatsapp_opt_out and $2) or (not email_opt_out and $3) or (not email_bounced and $4))",
                    )
                    .bind(person)
                    .bind(f.whatsapp_opt_out)
                    .bind(f.email_opt_out)
                    .bind(f.email_bounced)
                    .bind(studio)
                    .execute(&mut *c)
                    .await?
                    .rows_affected();
                }
                Ok(changed)
            })
            .await?;
        r.updated += changed;
        r.unchanged += batch.len() as u64 - changed;
    }
    ctx.report.steps.push(r);
    Ok(())
}
