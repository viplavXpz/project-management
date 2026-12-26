-- Run by deploy/release.sh after the new api serves, and by deploy/rollback.sh after the old one
-- does again. B20 (part 2b of migration 0144_audit_r2_sales_rules.sql), once more: the release
-- before still makes a never-reached lead a Call back when a rep misses it with "Call back on…",
-- between the migration and the new api (or after a rollback). The very same move
-- (`app.sales_b20_call_backs`), limited to Call backs written after 0144 ran, so nothing the
-- migration already settled, and no choice a rep made before it, is looked at again. Idempotent:
-- a lead moved back is at No response. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many leads it moved back.
-- On a database 0144 never reached (a release that stopped at an earlier migration, then rolled
-- back) it says so and changes nothing: 0144 itself moves them when it runs. Without a readable
-- migrations table it can't tell when 0144 ran, so it changes nothing either. Plain SQL, no psql
-- meta-commands.
-- When 0144 ran, read as the caller (postgres) before the role changes: the migrations table
-- belongs to whoever migrated.
do $check$
declare
    ran timestamptz;
begin
    if to_regclass('public._sqlx_migrations') is not null
       and has_table_privilege('public._sqlx_migrations', 'select') then
        execute 'select installed_on from public._sqlx_migrations where version = 144 and success'
            into ran;
    end if;
    perform set_config('xp.b20_since', coalesce(ran::text, ''), false);
end
$check$;
set role xp_migrator;
set lock_timeout = '3s';
do $b20$
declare
    n bigint;
begin
    if current_setting('xp.b20_since') = ''
       or to_regprocedure('app.sales_b20_call_backs(timestamptz)') is null then
        perform set_config('xp.b20',
            'b20-call-backs skipped: migration 0144 has not run (it moves these leads itself when it does)',
            false);
        return;
    end if;
    -- A minute before: an entry the release before saved while 0144 ran is looked at too (the
    -- migration may not have seen it; one it saw comes out the same).
    select app.sales_b20_call_backs(current_setting('xp.b20_since')::timestamptz
                                    - interval '1 minute')
      into n;
    perform set_config('xp.b20', n || ' never-reached Call backs moved back to No response', false);
end
$b20$;
select current_setting('xp.b20');
