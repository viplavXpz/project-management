//! Twenty workspace members matched to portal users by email. No user is created.

use std::collections::HashMap;

use uuid::Uuid;

use super::Ctx;
use crate::Result;
use crate::report::StepReport;

/// Load who can own people, who can author notes and the status lanes (always); report the
/// match when this step is selected.
pub async fn run(ctx: &mut Ctx) -> Result<()> {
    let studio = ctx.opts.studio;
    let (reps, users, statuses) = ctx
        .sink
        .run(async |c| {
            // One role per person (migration 0089): who can own people is whoever holds a
            // sales role, or an Admin who takes leads. A studio role and a sales grant are never
            // held together, so nobody is both.
            let reps: Vec<(String, Uuid)> = sqlx::query_as(
                "select lower(u.email::text), u.id from app.users u \
                 where u.studio_id = $1 and u.email is not null and u.status <> 'deactivated' \
                   and (exists (select 1 from app.sales_grants g where g.user_id = u.id) \
                        or exists (select 1 from app.sales_takes_leads t \
                                   join app.studio_memberships m on m.user_id = t.user_id \
                                   join app.roles r on r.id = m.role_id \
                                   where t.user_id = u.id and r.builtin_key = 'admin'))",
            )
            .bind(studio)
            .fetch_all(&mut *c)
            .await?;
            let users: Vec<(String, Uuid)> = sqlx::query_as(
                "select lower(email::text), id from app.users where studio_id = $1 and email is not null",
            )
            .bind(studio)
            .fetch_all(&mut *c)
            .await?;
            let statuses: Vec<(String, String)> =
                sqlx::query_as("select code, lane from app.sales_statuses where studio_id = $1")
                    .bind(studio)
                    .fetch_all(&mut *c)
                    .await?;
            Ok((reps, users, statuses))
        })
        .await?;
    ctx.look.reps = reps.into_iter().collect();
    ctx.look.users = users.into_iter().collect();
    ctx.look.statuses = statuses.into_iter().collect::<HashMap<_, _>>();

    if ctx.wants("reps") {
        let mut r = StepReport::new("reps");
        for m in &ctx.snap.members {
            r.read += 1;
            match m.email.as_deref() {
                Some(e) if ctx.look.reps.contains_key(e) => r.unchanged += 1,
                Some(_) => r.skip("no sales account here"),
                None => r.skip("member has no email"),
            }
        }
        r.note_n("matched to a sales account", r.unchanged);
        ctx.report.steps.push(r);
    }
    Ok(())
}
