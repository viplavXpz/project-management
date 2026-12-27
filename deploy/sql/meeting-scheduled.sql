-- Run by deploy/release.sh after the new api serves (and by rollback.sh at its end): round 7's
-- Meeting scheduled clean-up (item 1.4, B22) once more, for what the release before wrote between
-- migration 0149 and the swap. The same statement as the migration's: it calls
-- app.sales_meeting_scheduled_cleanup(), which 0149 made (see its header for what it changes and
-- for the read-only list of night-time meetings for reps to check). Idempotent: a second run
-- changes nothing. It never writes app.sales_meetings and never calls Google.
-- On a database 0149 never reached (a release that stopped at an earlier migration, then rolled
-- back) the function is missing: it says so and changes nothing, instead of failing.
-- Run as xp_migrator, as the migration was. Prints what it did.
-- Plain SQL, no psql meta-commands: the api tests run this file as it is.
set role xp_migrator;
set lock_timeout = '3s';
do $cleanup$
declare
    r record;
begin
    if to_regprocedure('app.sales_meeting_scheduled_cleanup()') is null then
        perform set_config('xp.meeting_scheduled',
            'meeting-scheduled skipped: app.sales_meeting_scheduled_cleanup() is missing (migration 0149 has not run), nothing changed',
            false);
        return;
    end if;
    select * into r from app.sales_meeting_scheduled_cleanup();
    perform set_config('xp.meeting_scheduled',
        r.times_from_booking || ' meeting times set from the booking, '
            || r.next_actions_moved || ' next actions moved after the meeting, '
            || r.night_to_check || ' night-time meetings with no booking to check by hand',
        false);
end
$cleanup$;
select current_setting('xp.meeting_scheduled');
