-- Round 7, area 1, item 1.4 (B22, the owner, 27 Dec): a one-off clean-up of open Meeting
-- scheduled leads. Expand-only: data only, no new object or column, nothing the release before
-- reads changes shape. Locks are waited for at most 3 s. It never writes app.sales_meetings and
-- never calls Google: the calendar and the reminders stay exactly as they are.
--
-- deploy/sql/meeting-scheduled.sql runs the same block again after the new api serves (for what
-- the release before writes meanwhile): the text between the "body" lines is the same in both
-- files (an api test checks it). Idempotent: a second run changes nothing. It leaves what it did
-- in the setting `xp.meeting_scheduled` (the last line prints it).
--
-- (a) An open MS lead with a confirmed booked meeting ahead (booked, confirmed, not cancelled,
--     later than now) whose meeting_at differs takes the booking's time. Before round 7, logging
--     MS again asked for the time again, and a retyped "03:30" for a 15:30 booking overwrote the
--     lead's time: later moves no longer followed it and client emails quoted it. One history
--     entry (kind `meeting`, `rule` and `reason` meeting_time_from_booking, no actor).
-- (b) An open MS lead whose meeting is ahead and whose next action is due (on or before the
--     lead's today) and dates from before the move to MS (on or before the day of its latest
--     change into MS, so the new rule would not have kept it): the next action becomes a Call on
--     the lead's day after the meeting, to log how it went (round 7's 1.1 rule), with no time and
--     nothing waited for. One history entry (kind `next_action`, `rule` and `reason`
--     ms_next_action, `no_call`, no actor). Before, the old call-back kept the lead at the top of
--     Priority every day until the meeting.
-- Left alone: MS leads whose meeting has passed (their due next action is right: log how it
-- went), leads with no change into MS on record, and every other status.
--
-- The lead's day is read in its own time zone when it has a valid one, else India's (the
-- country's zone is not known to SQL; imports fill the zone from the country).
--
-- Read-only, for the operator: MS leads with NO booked meeting and a meeting time between 00:00
-- and 06:59 on the lead's clock (probably an AM/PM slip), ids only, for their reps to check by
-- hand. Nothing is changed for them. The block counts them (`night_to_check`); to list them:
--
--   select p.id, p.owner_id from app.sales_people p
--    where p.status = 'MS' and p.lane = 'meeting' and p.meeting_at is not null
--      and not exists (select 1 from app.sales_meetings m
--                       where m.person_id = p.id and m.state = 'booked'
--                         and m.confirmed_at is not null and m.at > now())
--      and extract(hour from p.meeting_at at time zone coalesce(
--            (select z.name from pg_timezone_names z where z.name = p.time_zone),
--            'Asia/Kolkata')) < 7
--    order by p.owner_id, p.id;

set local lock_timeout = '3s';

do $cleanup$
declare
    times_from_booking int;
    next_actions_moved int;
    night_to_check int;
begin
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
