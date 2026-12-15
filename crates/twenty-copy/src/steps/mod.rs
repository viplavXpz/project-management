//! The steps, in the order they run. Each reads the snapshot of Twenty, writes through the
//! sink in batches and adds one [`StepReport`](crate::report::StepReport).

pub mod calls;
pub mod companies;
pub mod flags;
pub mod lists;
pub mod notes;
pub mod people;
pub mod recordings;
pub mod reps;
pub mod templates;
pub mod whatsapp;

use std::collections::HashMap;

use uuid::Uuid;

use crate::Result;
use crate::config::Options;
use crate::plan::Lookups;
use crate::report::Report;
use crate::sink::Sink;
use crate::source::Snapshot;

pub const STEPS: [&str; 10] = [
    "reps",
    "lists",
    "companies",
    "people",
    "notes",
    "calls",
    "flags",
    "templates",
    "whatsapp",
    "recordings",
];

pub struct Ctx {
    pub opts: Options,
    pub snap: Snapshot,
    pub sink: Sink,
    pub look: Lookups,
    pub report: Report,
}

impl Ctx {
    pub fn wants(&self, step: &str) -> bool {
        self.opts.only.as_deref().is_none_or(|o| o == step)
    }

    /// Reload the Twenty id -> portal id maps and the list names from the portal.
    pub async fn load_ids(&mut self) -> Result<()> {
        let studio = self.opts.studio;
        let (companies, people, lists) = self
            .sink
            .run(async |c| {
                let companies: Vec<(String, Uuid)> = sqlx::query_as(
                    "select twenty_id, company_id from app.company_sales where studio_id = $1 and twenty_id is not null \
                     union all select unnest(merged_twenty_ids), company_id from app.company_sales where studio_id = $1",
                )
                .bind(studio)
                .fetch_all(&mut *c)
                .await?;
                let people: Vec<(String, Uuid)> = sqlx::query_as(
                    "select twenty_id, id from app.sales_people where studio_id = $1 and twenty_id is not null",
                )
                .bind(studio)
                .fetch_all(&mut *c)
                .await?;
                let lists: Vec<(String, Uuid)> =
                    sqlx::query_as("select name, id from app.sales_lists where studio_id = $1")
                        .bind(studio)
                        .fetch_all(&mut *c)
                        .await?;
                Ok((companies, people, lists))
            })
            .await?;
        let parse = |v: Vec<(String, Uuid)>| -> HashMap<Uuid, Uuid> {
            v.into_iter()
                .filter_map(|(t, id)| Uuid::parse_str(&t).ok().map(|t| (t, id)))
                .collect()
        };
        self.look.companies = parse(companies);
        self.look.people = parse(people);
        self.look.lists = lists.into_iter().collect();
        Ok(())
    }
}
