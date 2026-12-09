//! `twenty-copy verify`: Twenty's counts against the portal's, plus 20 people compared field
//! by field. Output holds step names, counts, Twenty ids and field names only.

use std::collections::{BTreeSet, HashMap};

use sqlx::PgPool;
use uuid::Uuid;

use crate::config::Options;
use crate::steps::{Ctx, reps};
use crate::{Result, plan, run, source};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub step: String,
    /// Twenty's rows minus the rows counted as skipped.
    pub expected: u64,
    /// Rows in the portal that carry a Twenty id.
    pub found: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub checks: Vec<Check>,
    /// (Twenty person id, field name)
    pub mismatches: Vec<(String, String)>,
    /// People (Twenty id, or the portal id of a person made in the portal) whose number another
    /// rep's person also has. A warning, not a failure: the portal gives such a number to the
    /// sales lead rather than guess a rep, and the lead should leave it on one person.
    pub shared_numbers: Vec<String>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.mismatches.is_empty() && self.checks.iter().all(|c| c.expected == c.found)
    }

    pub fn failed_steps(&self) -> Vec<&str> {
        self.checks
            .iter()
            .filter(|c| c.expected != c.found)
            .map(|c| c.step.as_str())
            .collect()
    }

    pub fn render(&self) -> String {
        let mut out = format!("{:<12} {:>10} {:>10}\n", "step", "expected", "found");
        for c in &self.checks {
            out.push_str(&format!(
                "{:<12} {:>10} {:>10}{}\n",
                c.step,
                c.expected,
                c.found,
                if c.expected == c.found {
                    ""
                } else {
                    "   MISMATCH"
                }
            ));
        }
        for (id, field) in &self.mismatches {
            out.push_str(&format!("person {id}: field {field} differs\n"));
        }
        for id in &self.shared_numbers {
            out.push_str(&format!(
                "person {id}: number shared with another rep's person (warning: for the sales lead)\n"
            ));
        }
        out.push_str(if self.ok() {
            "verify: ok\n"
        } else {
            "verify: FAILED\n"
        });
        out
    }
}

pub async fn verify(opts: &Options) -> Result<Outcome> {
    let src = source::connect(&opts.twenty_url).await?;
    let dst = run::connect_portal(&opts.portal_url).await?;
    verify_pools(opts, &src, dst).await
}

pub async fn verify_pools(opts: &Options, src: &PgPool, dst: PgPool) -> Result<Outcome> {
    let mut o = opts.clone();
    o.only = Some("verify".into());
    o.dry_run = false;
    let mut ctx: Ctx = run::open(&o, src, dst.clone()).await?;
    reps::run(&mut ctx).await?;
    ctx.load_ids().await?;
    let studio = opts.studio;
    let snap = &ctx.snap;
    let look = &ctx.look;
    let mut out = Outcome::default();

    let count = |sql: &'static str| {
        let dst = dst.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .bind(studio)
                .fetch_one(&dst)
                .await
                .map(|n| n as u64)
        }
    };

    // lists
    let names: BTreeSet<&String> = snap
        .people
        .iter()
        .filter(|p| !p.deleted)
        .filter_map(|p| p.import_list_name.as_ref())
        .collect();
    out.checks.push(Check {
        step: "lists".into(),
        expected: names.len() as u64,
        found: look.lists.keys().filter(|n| names.contains(n)).count() as u64,
    });
    // companies
    let companies = snap
        .companies
        .iter()
        .filter(|c| !c.deleted && !c.name.is_empty())
        .count() as u64;
    out.checks.push(Check { step: "companies".into(), expected: companies, found: count("select count(*) from app.sales_companies where studio_id = $1 and twenty_id is not null").await? });
    // people
    let people = snap.people.iter().filter(|p| !p.deleted).count() as u64;
    out.checks.push(Check {
        step: "people".into(),
        expected: people,
        found: count(
            "select count(*) from app.sales_people where studio_id = $1 and twenty_id is not null",
        )
        .await?,
    });
    // notes and remarks
    let mut notes = 0u64;
    for n in snap
        .notes
        .iter()
        .filter(|n| !n.deleted && plan::plan_note(n).is_some())
    {
        notes += n
            .people
            .iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|p| look.people.contains_key(p))
            .count() as u64;
    }
    out.checks.push(Check { step: "notes".into(), expected: notes, found: count("select count(*) from app.sales_timeline where studio_id = $1 and twenty_id like 'note:%'").await? });
    let remarks = snap
        .people
        .iter()
        .filter(|p| !p.deleted && p.sdr_remarks.is_some() && look.people.contains_key(&p.id))
        .count() as u64;
    out.checks.push(Check { step: "remarks".into(), expected: remarks, found: count("select count(*) from app.sales_timeline where studio_id = $1 and twenty_id like 'remarks:%'").await? });
    // calls
    if let Some(calls) = &snap.calls {
        let members = plan::Members::new(snap);
        let expected = calls
            .iter()
            .filter(|c| !c.deleted)
            .filter(|c| {
                let rep = c
                    .rep_member
                    .and_then(|m| members.email(m))
                    .and_then(|e| look.reps.get(e).or_else(|| look.users.get(e)));
                (c.direction == "IN" || rep.is_some()) && plan::call_number(c).is_some()
            })
            .count() as u64;
        out.checks.push(Check { step: "calls".into(), expected, found: count("select count(*) from app.sales_calls where studio_id = $1 and twenty_id is not null").await? });
    }
    // whatsapp
    let wa = snap
        .whatsapp
        .iter()
        .filter(|m| !m.deleted && m.person.is_some_and(|p| look.people.contains_key(&p)))
        .count() as u64;
    out.checks.push(Check {
        step: "whatsapp".into(),
        expected: wa,
        found: count("select count(*) from app.sales_wa_messages where studio_id = $1 and twenty_id is not null").await?,
    });
    // flags: every person Twenty marks must carry the flag here
    let mut wanted = 0u64;
    let mut set = 0u64;
    for p in snap.people.iter().filter(|p| !p.deleted) {
        let Some(id) = look.people.get(&p.id) else {
            continue;
        };
        for (want, col) in [
            (p.opt_out_whatsapp, "whatsapp_opt_out"),
            (p.campaign_unsubscribed_at.is_some(), "email_opt_out"),
            (p.campaign_bounced_at.is_some(), "email_bounced"),
        ] {
            if want {
                wanted += 1;
                let ok: bool = sqlx::query_scalar(&format!(
                    "select {col} from app.sales_people where id = $1"
                ))
                .bind(id)
                .fetch_one(&dst)
                .await?;
                set += u64::from(ok);
            }
        }
    }
    out.checks.push(Check {
        step: "flags".into(),
        expected: wanted,
        found: set,
    });

    // Numbers that people of more than one rep have (ids only, never the number).
    out.shared_numbers = sqlx::query_scalar(
        "select distinct coalesce(p.twenty_id, p.id::text) \
         from app.sales_phones ph join app.sales_people p on p.id = ph.person_id \
         where ph.studio_id = $1 and ph.valid and p.owner_id is not null \
           and ph.e164 in ( \
             select ph2.e164 from app.sales_phones ph2 \
             join app.sales_people p2 on p2.id = ph2.person_id \
             where ph2.studio_id = $1 and ph2.valid and p2.owner_id is not null \
             group by ph2.e164 having count(distinct p2.owner_id) > 1) \
         order by 1",
    )
    .bind(studio)
    .fetch_all(&dst)
    .await?;

    // 20 people compared field by field.
    let company_owner: HashMap<Uuid, Option<Uuid>> = {
        let ids: Vec<Uuid> = look.companies.values().copied().collect();
        sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
            "select id, owner_id from app.sales_companies where id = any($1)",
        )
        .bind(&ids)
        .fetch_all(&dst)
        .await?
        .into_iter()
        .collect()
    };
    let members = plan::Members::new(snap);
    let links = plan::links_by_person(snap);
    let mut sample: Vec<&crate::source::Person> = snap
        .people
        .iter()
        .filter(|p| !p.deleted && look.people.contains_key(&p.id))
        .collect();
    let salt = opts.now.timestamp();
    sample.sort_by_key(|p| {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (p.id, salt).hash(&mut h);
        h.finish()
    });
    for p in sample.into_iter().take(20) {
        let portal = look.people[&p.id];
        let company = p.company_id.and_then(|c| look.companies.get(&c).copied());
        let own = plan::person_rep(p, &links, &members, look)
            .ok()
            .flatten()
            .map(|(u, _)| u);
        let owner = match company {
            Some(c) => company_owner.get(&c).copied().flatten(),
            None => own,
        };
        let plan = plan::person_plan(p, look, company, owner);
        let json = serde_json::Value::Object(plan.fields.clone()).to_string();
        let checks = plan
            .fields
            .keys()
            .map(|k| format!("('{k}', t.{k} is distinct from r.{k})"))
            .collect::<Vec<_>>()
            .join(", ");
        let bad: Vec<String> = sqlx::query_scalar(&format!(
            "select v.f from app.sales_people t \
             cross join jsonb_populate_record(null::app.sales_people, $2::jsonb) r \
             cross join lateral (values {checks}) v(f, bad) where t.id = $1 and v.bad"
        ))
        .bind(portal)
        .bind(json)
        .fetch_all(&dst)
        .await?;
        for field in bad {
            out.mismatches.push((p.id.to_string(), field));
        }
    }
    Ok(out)
}
