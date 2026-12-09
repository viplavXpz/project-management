//! One list per distinct import list name.

use std::collections::BTreeSet;

use super::Ctx;
use crate::Result;
use crate::report::StepReport;
use crate::sink::BATCH;

pub async fn run(ctx: &mut Ctx) -> Result<()> {
    if !ctx.wants("lists") {
        return Ok(());
    }
    let studio = ctx.opts.studio;
    let names: Vec<String> = ctx
        .snap
        .people
        .iter()
        .filter(|p| !p.deleted)
        .filter_map(|p| p.import_list_name.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut r = StepReport::new("lists");
    r.read = names.len() as u64;
    for batch in names.chunks(BATCH) {
        let created = ctx
            .sink
            .run(async |c| {
                let mut created = 0u64;
                for name in batch {
                    let n = sqlx::query(
                        "insert into app.sales_lists (studio_id, name, source, twenty_id) \
                         values ($1, $2, 'twenty', $2) on conflict (studio_id, name) do nothing",
                    )
                    .bind(studio)
                    .bind(name)
                    .execute(&mut *c)
                    .await?
                    .rows_affected();
                    created += n;
                }
                Ok(created)
            })
            .await?;
        r.created += created;
        r.unchanged += batch.len() as u64 - created;
    }
    ctx.report.steps.push(r);
    ctx.load_ids().await
}
