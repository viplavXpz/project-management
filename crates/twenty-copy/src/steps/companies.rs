//! Companies, into the one company record (migration 0097: `app.companies` and its sales part,
//! through the owner-only view `app.company_rows`), matched on the Twenty id. A company has no
//! owner (15 Dec): each person keeps their own rep. Companies whose people are with more than one
//! rep are still listed in the report.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use uuid::Uuid;

use super::Ctx;
use crate::Result;
use crate::engine::{self, Fields, Outcome, Spec};
use crate::plan::{self, Members};
use crate::report::StepReport;
use crate::sink::BATCH;
use crate::source::Person;

pub const SPEC: Spec = Spec {
    table: "company_rows",
    kind: "sales_companies",
    insert: true,
};

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("companies") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let now = ctx.opts.now;
    let wins = ctx.opts.twenty_wins;

    let members = Members::new(&ctx.snap);
    let links = plan::links_by_person(&ctx.snap);
    let mut by_company: HashMap<Uuid, Vec<&Person>> = HashMap::new();
    for p in ctx.snap.people.iter().filter(|p| !p.deleted) {
        if let Some(c) = p.company_id {
            by_company.entry(c).or_default().push(p);
        }
    }

    let mut r = StepReport::new("companies");
    let mut rows: Vec<(String, Fields)> = Vec::new();
    let mut splits = Vec::new();
    for c in &ctx.snap.companies {
        r.read += 1;
        if c.deleted {
            r.skip("deleted in Twenty");
            continue;
        }
        if c.name.is_empty() {
            r.skip("company has no name");
            continue;
        }
        let people: &[&Person] = by_company.get(&c.id).map_or(&[], |v| v.as_slice());
        let reps: Vec<(&Person, Option<(Uuid, String)>)> = people
            .iter()
            .map(|p| {
                (
                    *p,
                    plan::person_rep(p, &links, &members, &ctx.look)
                        .ok()
                        .flatten(),
                )
            })
            .collect();
        let choice = plan::choose_company_owner(c.id, &reps);
        splits.extend(choice.split);

        // The country the most of its people's numbers come from.
        let mut countries: BTreeMap<String, u32> = BTreeMap::new();
        for p in people {
            if let Some(cc) = plan::phones_of(p)
                .into_iter()
                .find(|x| x.valid)
                .and_then(|x| x.country)
            {
                *countries.entry(cc).or_default() += 1;
            }
        }
        let country = countries
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(c, _)| c.clone());
        let website = c
            .website
            .clone()
            .or_else(|| plan::first_some(people, |p| p.co_website.as_ref()));
        let location = c
            .city
            .clone()
            .or_else(|| plan::first_some(people, |p| p.location.as_ref()));

        let mut f = Fields::new();
        f.insert("name".into(), json!(c.name));
        f.insert("website".into(), website.map_or(Value::Null, |v| json!(v)));
        f.insert(
            "location".into(),
            location.map_or(Value::Null, |v| json!(v)),
        );
        f.insert("country".into(), country.map_or(Value::Null, |v| json!(v)));
        f.insert(
            "segment".into(),
            plan::first_some(people, |p| p.segment.as_ref()).map_or(Value::Null, |v| json!(v)),
        );
        f.insert(
            "sub_segment".into(),
            plan::first_some(people, |p| p.sub_segment.as_ref()).map_or(Value::Null, |v| json!(v)),
        );
        f.insert(
            "created_at".into(),
            json!(
                c.created_at
                    .to_rfc3339_opts(chrono::SecondsFormat::Micros, true)
            ),
        );
        rows.push((c.id.to_string(), f));
    }
    splits.sort_by(|a, b| a.company_twenty_id.cmp(&b.company_twenty_id));
    ctx.report.split_companies = splits;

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
    ctx.load_ids().await
}
