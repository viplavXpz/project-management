//! The whole copy, step by step.

use std::str::FromStr;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use crate::config::Options;
use crate::plan::Lookups;
use crate::report::Report;
use crate::sink::Sink;
use crate::steps::{self, Ctx, STEPS};
use crate::{Error, Result, engine, source};

pub async fn connect_portal(url: &str) -> Result<PgPool> {
    let options =
        PgConnectOptions::from_str(url).map_err(|e| Error::Other(format!("portal url: {e}")))?;
    Ok(PgPoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await?)
}

/// Copy from the Twenty database at `opts.twenty_url` into the portal at `opts.portal_url`.
pub async fn run(opts: &Options) -> Result<Report> {
    let src = source::connect(&opts.twenty_url).await?;
    let dst = connect_portal(&opts.portal_url).await?;
    run_pools(opts, &src, dst).await
}

/// The same with pools already open (tests).
pub async fn run_pools(opts: &Options, src: &PgPool, dst: PgPool) -> Result<Report> {
    if let Some(only) = &opts.only
        && !STEPS.contains(&only.as_str())
    {
        return Err(Error::Other(format!(
            "unknown step {only}; steps are {}",
            STEPS.join(", ")
        )));
    }
    let mut ctx = open(opts, src, dst).await?;
    ctx.report.dry_run = opts.dry_run;
    ctx.sink
        .run(async |c| engine::ensure_state(c).await)
        .await?;
    steps::reps::run(&mut ctx).await?;
    ctx.load_ids().await?;
    steps::lists::run(&mut ctx).await?;
    steps::companies::run(&mut ctx).await?;
    steps::people::run(&mut ctx).await?;
    steps::notes::run(&mut ctx).await?;
    steps::calls::run(&mut ctx).await?;
    steps::flags::run(&mut ctx).await?;
    steps::templates::run(&mut ctx).await?;
    steps::whatsapp::run(&mut ctx).await?;
    steps::recordings::run(&mut ctx).await?;
    finalize(&mut ctx).await?;
    let Ctx { sink, report, .. } = ctx;
    sink.finish().await?;
    Ok(report)
}

/// Read Twenty and load what the portal knows; no step has run.
pub async fn open(opts: &Options, src: &PgPool, dst: PgPool) -> Result<Ctx> {
    let snap = source::load(src, &opts.schema).await?;
    let sink = Sink::new(dst, opts.dry_run).await?;
    Ok(Ctx {
        opts: opts.clone(),
        snap,
        sink,
        look: Lookups::default(),
        report: Report::default(),
    })
}

/// A person's "last activity" is their newest timeline entry or call.
async fn finalize(ctx: &mut Ctx) -> Result<()> {
    let studio = ctx.opts.studio;
    ctx.sink
        .run(async |c| {
            sqlx::query(
                "update app.sales_people p set last_activity_at = greatest(p.last_activity_at, t.at, p.last_call_at) \
                 from (select person_id, max(at) as at from app.sales_timeline \
                       where studio_id = $1 and twenty_id is not null group by person_id) t \
                 where p.id = t.person_id and p.studio_id = $1 \
                   and p.last_activity_at is distinct from greatest(p.last_activity_at, t.at, p.last_call_at)",
            )
            .bind(studio)
            .execute(&mut *c)
            .await?;
            Ok(())
        })
        .await
}
