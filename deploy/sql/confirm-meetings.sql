-- Run by deploy/release.sh after the new api serves (and by rollback.sh at its end). The same
-- UPDATE as migration 0146_meeting_confirmed.sql's backfill, once more: a meeting the release
-- before booked between the migration and the new api has its Meet link and its "Meeting booked"
-- entry but no `confirmed_at`, so the new release would delete its reminders, refuse to move it
-- and offer Book again. Idempotent. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many meetings it confirmed.
-- Round 5, 9.5: on a database 0146 never reached (a release that stopped at an earlier
-- migration, then rolled back) there is no `confirmed_at` and nothing to confirm: it says so and
-- changes nothing, instead of failing (and printing a command that fails too).
-- Plain SQL, no psql meta-commands: the api tests run this file as it is.
set role xp_migrator;
set lock_timeout = '3s';
do $confirm$
declare
    n bigint;
begin
    if not exists (select 1 from pg_attribute
                    where attrelid = to_regclass('app.sales_meetings')
                      and attname = 'confirmed_at' and not attisdropped) then
        perform set_config('xp.confirm_meetings',
            'confirm-meetings skipped: app.sales_meetings has no confirmed_at (migration 0146 has not run), nothing to confirm',
            false);
        return;
    end if;
    with confirmed as (
        update app.sales_meetings m
           set confirmed_at = coalesce(
                   (select min(t.at) from app.sales_timeline t
                     where t.person_id = m.person_id and t.ref_id = m.id and t.kind = 'meeting'
                       and t.summary like 'Meeting booked%'),
                   m.created_at)
         where m.confirmed_at is null
           and (m.meet_url is not null
                or exists (select 1 from app.sales_timeline t
                            where t.person_id = m.person_id and t.ref_id = m.id and t.kind = 'meeting'
                              and t.summary like 'Meeting booked%'))
        returning 1
    )
    select count(*) into n from confirmed;
    perform set_config('xp.confirm_meetings', n || ' meetings confirmed', false);
end
$confirm$;
select current_setting('xp.confirm_meetings');
