//! People and their phone numbers. One owner per person: the primary assignee, or the owner
//! of the company when the person works at one (the database keeps the two equal).

use std::collections::BTreeMap;

use uuid::Uuid;

use super::Ctx;
use crate::Result;
use crate::engine::{self, Outcome, Spec};
use crate::plan::{self, Members, PersonPlan, PhoneOut};
use crate::report::StepReport;
use crate::sink::BATCH;

pub const SPEC: Spec = Spec {
    table: "sales_people",
    kind: "sales_people",
    insert: true,
};

struct Row {
    twenty_id: String,
    plan: PersonPlan,
}

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("people") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let wins = ctx.opts.twenty_wins;

    // The company's owner as it now stands in the portal.
    let company_owner: BTreeMap<Uuid, Option<Uuid>> = {
        let ids: Vec<Uuid> = ctx.look.companies.values().copied().collect();
        let rows: Vec<(Uuid, Option<Uuid>)> = ctx
            .sink
            .run(async |c| {
                Ok(sqlx::query_as(
                    "select id, owner_id from app.sales_companies where id = any($1)",
                )
                .bind(&ids)
                .fetch_all(&mut *c)
                .await?)
            })
            .await?;
        rows.into_iter().collect()
    };

    let members = Members::new(&ctx.snap);
    let links = plan::links_by_person(&ctx.snap);
    let mut r = StepReport::new("people");
    let mut ph = StepReport::new("phones");
    let mut rows: Vec<Row> = Vec::new();
    let mut unmatched: BTreeMap<String, u64> = BTreeMap::new();
    for p in &ctx.snap.people {
        r.read += 1;
        if p.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        let own_rep = match plan::person_rep(p, &links, &members, &ctx.look) {
            Ok(rep) => rep.map(|(u, _)| u),
            Err(email) => {
                *unmatched.entry(email).or_default() += 1;
                None
            }
        };
        let company = p
            .company_id
            .and_then(|c| ctx.look.companies.get(&c).copied());
        let owner = match company {
            Some(c) => company_owner.get(&c).copied().flatten(),
            None => own_rep,
        };
        let plan = plan::person_plan(p, &ctx.look, company, owner);
        if plan.name_filled {
            r.note("name was empty, filled from the email or number");
        }
        if plan.status_unknown_code {
            r.note("status not in the portal's list, set to UNKNOWN");
        }
        if plan.meeting_time_assumed {
            r.note("meeting had no readable time, noon used");
        }
        if p.additional_emails > 0 {
            r.note("has additional emails (no place for them, not copied)");
        }
        if p.has_apollo_extra {
            r.note("has Apollo extra text (not copied)");
        }
        if owner.is_none() {
            r.note("left unassigned");
        }
        rows.push(Row {
            twenty_id: p.id.to_string(),
            plan,
        });
    }
    ctx.report.unmatched_reps = unmatched.into_iter().collect();

    for batch in rows.chunks(BATCH) {
        let results = ctx
            .sink
            .run(async |conn| {
                let mut out: Vec<(Outcome, Vec<(PhoneOut, bool)>)> =
                    Vec::with_capacity(batch.len());
                for row in batch {
                    let o = engine::apply(
                        conn,
                        studio,
                        now,
                        wins,
                        SPEC,
                        &row.twenty_id,
                        &row.plan.fields,
                    )
                    .await?;
                    let id = o.id().expect("people are always inserted");
                    out.push((o, sync_phones(conn, studio, id, &row.plan.phones).await?));
                }
                Ok(out)
            })
            .await?;
        for (o, phones) in results {
            match o {
                Outcome::Created(_) => r.created += 1,
                Outcome::Updated(_) => r.updated += 1,
                Outcome::Unchanged(_) => r.unchanged += 1,
                Outcome::Missing => {}
            }
            for (phone, created) in phones {
                ph.read += 1;
                if created {
                    ph.created += 1;
                } else {
                    ph.unchanged += 1;
                }
                if !phone.valid {
                    ph.note("kept as text, not a valid number");
                }
            }
        }
    }

    // One consistency pass: a person's owner is their company's.
    let fixed = ctx
        .sink
        .run(async |c| {
            Ok(sqlx::query(
                "update app.sales_people p set owner_id = c.owner_id \
                 from app.sales_companies c \
                 where p.company_id = c.id and p.studio_id = $1 and p.twenty_id is not null \
                   and p.owner_id is distinct from c.owner_id",
            )
            .bind(studio)
            .execute(&mut *c)
            .await?
            .rows_affected())
        })
        .await?;
    r.note_n("owner set to the company's owner in the final pass", fixed);

    ctx.report.steps.push(r);
    ctx.report.steps.push(ph);
    ctx.load_ids().await
}

/// Add the numbers the person does not have yet. The first number is main only when the
/// person has no main number. Numbers added in the portal stay.
async fn sync_phones(
    conn: &mut sqlx::PgConnection,
    studio: Uuid,
    person: Uuid,
    phones: &[PhoneOut],
) -> Result<Vec<(PhoneOut, bool)>> {
    let have: Vec<String> =
        sqlx::query_scalar("select e164 from app.sales_phones where person_id = $1")
            .bind(person)
            .fetch_all(&mut *conn)
            .await?;
    let mut has_main: bool = sqlx::query_scalar(
        "select exists (select 1 from app.sales_phones where person_id = $1 and is_main)",
    )
    .bind(person)
    .fetch_one(&mut *conn)
    .await?;
    let mut out = Vec::new();
    for ph in phones {
        if have.contains(&ph.e164) {
            out.push((ph.clone(), false));
            continue;
        }
        let main = ph.is_main && !has_main;
        sqlx::query(
            "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid) \
             values ($1, $2, $3, $4, $5, $6)",
        )
        .bind(studio)
        .bind(person)
        .bind(&ph.e164)
        .bind(main)
        .bind(&ph.raw)
        .bind(ph.valid)
        .execute(&mut *conn)
        .await?;
        has_main |= main;
        out.push((ph.clone(), true));
    }
    Ok(out)
}
