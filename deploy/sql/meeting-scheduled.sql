-- Run by deploy/release.sh after the new api serves (and by rollback.sh at its end): round 7's
-- Meeting scheduled clean-up (item 1.4, B22) once more, for what the release before wrote between
-- migration 0149 and the swap. The text between the "body" lines is migration
-- 0149_meeting_scheduled_cleanup.sql's own (an api test checks it); see its header for what it
-- changes and for the read-only list of night-time meetings for reps to check. Idempotent: a
-- second run changes nothing. It never writes app.sales_meetings and never calls Google.
-- On a database 0149 never reached (a release that stopped at an earlier migration, then rolled
-- back) it says so and changes nothing. Run as xp_migrator, as the migration was (forced row
-- security, owner policy). Prints what it did. Plain SQL, no psql meta-commands: the api tests
-- run this file as it is. Its last line prints what it did: on a second run, "0 meeting times
-- ... 0 next actions ..." with only the night-time count left (those are never changed).
-- Whether 0149 ran, read as the caller (postgres) before the role changes: the migrations table
-- belongs to whoever migrated. A database without the table (or not readable) is taken as
-- migrated: the block uses nothing newer than 0149.
do $check$
declare
    applied boolean := true;
begin
    if to_regclass('public._sqlx_migrations') is not null
       and has_table_privilege('public._sqlx_migrations', 'select') then
        execute 'select exists (select 1 from public._sqlx_migrations where version = 149 and success)'
            into applied;
    end if;
    perform set_config('xp.meeting_scheduled_ready', applied::text, false);
end
$check$;
set role xp_migrator;
set lock_timeout = '3s';
do $cleanup$
declare
    times_from_booking int;
    next_actions_moved int;
    night_to_check int;
begin
    if current_setting('xp.meeting_scheduled_ready') <> 'true' then
        perform set_config('xp.meeting_scheduled',
            'meeting-scheduled skipped: migration 0149 has not run (it does this clean-up itself when it does)',
            false);
        return;
    end if;
    -- body: start
    -- (a) The booked meeting's time.
    with booked as (
        select distinct on (m.person_id) m.person_id, m.id, m.at
        from app.sales_meetings m
        where m.state = 'booked' and m.confirmed_at is not null and m.at > now()
        order by m.person_id, m.at, m.id
    ),
    targets as (
        select p.id, p.studio_id, p.meeting_at as was, b.id as meeting_id, b.at
        from app.sales_people p
        join booked b on b.person_id = p.id
        where p.status = 'MS' and p.lane = 'meeting'
          and p.meeting_at is distinct from b.at
    ),
    fixed as (
        update app.sales_people p
           set meeting_at = t.at, updated_at = now()
          from targets t
         where p.id = t.id
           -- Re-checked on the row itself: a change the release before commits meanwhile wins.
           and p.status = 'MS' and p.lane = 'meeting'
        returning p.id
    )
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select t.studio_id, t.id, now(), null, 'meeting',
           'Meeting time set to the booked meeting''s time',
           jsonb_build_object('rule', 'meeting_time_from_booking',
                              'reason', 'meeting_time_from_booking',
                              'from', t.was, 'at', t.at, 'meeting_id', t.meeting_id)
    from targets t
    join fixed f on f.id = t.id;
    get diagnostics times_from_booking = row_count;

    -- (b) The call after the meeting, for a next action left from before the move to MS.
    with targets as (
        select p.id, p.studio_id, p.follow_up_on as was_on, p.follow_up_action as was_action,
               ((p.meeting_at at time zone z.tz)::date + 1) as after_day
        from app.sales_people p
        cross join lateral (
            select coalesce((select n.name from pg_timezone_names n where n.name = p.time_zone),
                            'Asia/Kolkata') as tz
        ) z
        cross join lateral (
            select max(t.at) as moved_at
            from app.sales_timeline t
            where t.person_id = p.id and t.kind in ('status', 'call')
              and t.data ->> 'to' = 'MS' and t.data ->> 'from' is distinct from 'MS'
        ) mv
        where p.status = 'MS' and p.lane = 'meeting'
          and p.meeting_at > now()
          and p.follow_up_on is not null
          and p.follow_up_on <= (now() at time zone z.tz)::date
          and mv.moved_at is not null
          and p.follow_up_on <= (mv.moved_at at time zone z.tz)::date
    ),
    moved as (
        update app.sales_people p
           set follow_up_on = t.after_day, follow_up_time = null, follow_up_action = 'call',
               waiting_for = null, updated_at = now()
          from targets t
         where p.id = t.id
           and p.status = 'MS' and p.lane = 'meeting'
           and p.follow_up_on is not distinct from t.was_on
        returning p.id
    )
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select t.studio_id, t.id, now(), null, 'next_action',
           'Next action: call on ' || to_char(t.after_day, 'Dy FMDD Mon')
               || ' to log how the meeting went',
           jsonb_build_object('rule', 'ms_next_action', 'reason', 'ms_next_action',
                              'no_call', true,
                              'follow_up_on', t.after_day, 'follow_up_action', 'call',
                              'was_follow_up_on', t.was_on,
                              'was_follow_up_action', t.was_action)
    from targets t
    join moved m on m.id = t.id;
    get diagnostics next_actions_moved = row_count;

    -- Read only: MS leads with no booking and a night-time meeting, for their reps to check.
    select count(*)::int into night_to_check
    from app.sales_people p
    where p.status = 'MS' and p.lane = 'meeting' and p.meeting_at is not null
      and not exists (select 1 from app.sales_meetings m
                      where m.person_id = p.id and m.state = 'booked'
                        and m.confirmed_at is not null and m.at > now())
      and extract(hour from p.meeting_at at time zone coalesce(
            (select z.name from pg_timezone_names z where z.name = p.time_zone),
            'Asia/Kolkata')) < 7;
    perform set_config('xp.meeting_scheduled',
        times_from_booking || ' meeting times set from the booking, '
            || next_actions_moved || ' next actions moved after the meeting, '
            || night_to_check || ' night-time meetings with no booking to check by hand',
        false);
    -- body: end
end
$cleanup$;
select current_setting('xp.meeting_scheduled');
