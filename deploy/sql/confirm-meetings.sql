-- Run by deploy/release.sh after the new api serves (and by rollback.sh at its end). The same
-- UPDATE as migration 0146_meeting_confirmed.sql's backfill, once more: a meeting the release
-- before booked between the migration and the new api has its Meet link and its "Meeting booked"
-- entry but no `confirmed_at`, so the new release would delete its reminders, refuse to move it
-- and offer Book again. Idempotent. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints how many meetings it confirmed.
set role xp_migrator;
set lock_timeout = '3s';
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
select count(*) || ' meetings confirmed' from confirmed;
