-- Run by deploy/release.sh after the new api serves. The same UPDATE as part 1 of migration
-- 0144_audit_r2_sales_rules.sql, once more: a bulk status change made by the release before,
-- between the migration and the new api, wrote entries without `bulk` and `no_call`, which would
-- count as calls for good. Idempotent. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many entries it tagged.
-- Round 5, 9.5: on a database 0144 never reached (a release that stopped at an earlier
-- migration, then rolled back) it says so and changes nothing: 0144 itself tags them when it
-- runs. Plain SQL, no psql meta-commands.
-- Whether 0144 ran, read as the caller (postgres) before the role changes: the migrations table
-- belongs to whoever migrated. A database without the table (or not readable) is taken as
-- migrated: the UPDATE uses nothing newer than 0144's own columns.
do $check$
declare
    applied boolean := true;
begin
    if to_regclass('public._sqlx_migrations') is not null
       and has_table_privilege('public._sqlx_migrations', 'select') then
        execute 'select exists (select 1 from public._sqlx_migrations where version = 144 and success)'
            into applied;
    end if;
    perform set_config('xp.retag_bulk_ready', applied::text, false);
end
$check$;
set role xp_migrator;
set lock_timeout = '3s';
do $retag$
declare
    n bigint;
begin
    if current_setting('xp.retag_bulk_ready') <> 'true' then
        perform set_config('xp.retag_bulk',
            'retag-bulk skipped: migration 0144 has not run (it tags these entries itself when it does)',
            false);
        return;
    end if;
    with tagged as (
        update app.sales_timeline t
           set data = t.data || '{"bulk": true, "no_call": true}'::jsonb
          from app.audit_events a
         where a.action = 'sales.bulk_changed'
           and a.data -> 'change' ->> 'kind' = 'status'
           and a.studio_id = t.studio_id
           and a.actor_user_id = t.actor_id
           and a.at = t.at
           and t.kind = 'status'
           and not (t.data ? 'bulk' and t.data ? 'no_call')
        returning 1
    )
    select count(*) into n from tagged;
    perform set_config('xp.retag_bulk', n || ' bulk status entries tagged', false);
end
$retag$;
select current_setting('xp.retag_bulk');
