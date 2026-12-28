-- Run by deploy/release.sh after the new api serves (and by rollback.sh at its end), after
-- meeting-scheduled.sql. A one-off data fix (28 Dec) for what migration 0149's clean-up (b) left:
-- an open Meeting scheduled lead with a booked meeting still ahead and a next action that is due
-- stays at the top of Today's Priority. 0149 only moved next actions DATED on or before the day of
-- the latest move into MS. A lead set to Mail brochure with a next action two days on, then moved
-- to MS the day before that by the old api (which kept the next action), was skipped: its next
-- action is dated a day after the move, and it is due now. Round 7 (1.1) handles new moves into
-- MS; this fixes the rows from before it.
-- Which leads: status MS, lane meeting, a confirmed booked meeting still ahead (and the lead's
-- meeting time ahead), a next action due (on or before the lead's today, in its time zone, else
-- Asia/Kolkata), and that next action set BEFORE the latest change into MS. "Set" is read from the
-- timeline: the latest status or call entry with a follow_up_on, or next_action or follow_up entry
-- with a date, against the latest status or call entry that moved the lead into MS (from another
-- status). An entry later than the move means the rep set the next action after it, on purpose:
-- left alone. The move's own entry, or no entry at all, counts as before (when it cannot tell, it
-- moves it). Passed meetings and leads with no booking are left alone.
-- What it does: the next action becomes a call on the lead's day after the meeting, no time,
-- nothing waited for (as 0149's (b)), with one "Next action" entry per lead (rule and reason
-- ms_overdue_next_action, no_call, no actor, the old date kept as was_follow_up_on).
-- Idempotent: a moved next action is no longer due, so a second run changes nothing. It never
-- writes app.sales_meetings and never calls Google. A rollback does not undo it (no rollback
-- needs to: the old next action was a mistake). On a database without the columns it reads (a
-- release that stopped before 0146, then rolled back) it says so and changes nothing. Run as
-- xp_migrator (forced row security, owner policy). Plain SQL, no psql meta-commands: the api
-- tests run this file as it is. Its last line prints "N overdue next actions moved after the
-- meeting".
set role xp_migrator;
set lock_timeout = '3s';
do $overdue$
declare
    missing text;
    n int;
begin
    select string_agg(c.tbl || '.' || c.col, ', ' order by c.tbl, c.col) into missing
    from (values ('app.sales_meetings', 'confirmed_at'), ('app.sales_meetings', 'state'),
                 ('app.sales_people', 'follow_up_on'), ('app.sales_people', 'follow_up_time'),
                 ('app.sales_people', 'follow_up_action'), ('app.sales_people', 'waiting_for'),
                 ('app.sales_people', 'meeting_at'), ('app.sales_people', 'lane'),
                 ('app.sales_people', 'time_zone'), ('app.sales_timeline', 'data')) c(tbl, col)
    where not exists (select 1 from pg_attribute a
                       where a.attrelid = to_regclass(c.tbl) and a.attname = c.col
                         and not a.attisdropped);
    if missing is not null then
        perform set_config('xp.ms_overdue',
            '0 overdue next actions moved after the meeting (skipped: no ' || missing
                || ', its migration has not run)',
            false);
        return;
    end if;
    with targets as (
        select p.id, p.studio_id, p.follow_up_on as was_on, p.follow_up_action as was_action,
               ((p.meeting_at at time zone z.tz)::date + 1) as after_day
        from app.sales_people p
        cross join lateral (
            select coalesce((select tz.name from pg_timezone_names tz where tz.name = p.time_zone),
                            'Asia/Kolkata') as tz
        ) z
        -- The latest change into MS.
        cross join lateral (
            select max(t.at) as moved_at
            from app.sales_timeline t
            where t.person_id = p.id and t.kind in ('status', 'call')
              and t.data ->> 'to' = 'MS' and t.data ->> 'from' is distinct from 'MS'
        ) mv
        -- The latest entry that set a next action date.
        cross join lateral (
            select max(t.at) as set_at
            from app.sales_timeline t
            where t.person_id = p.id
              and ((t.kind in ('status', 'call') and t.data ->> 'follow_up_on' is not null)
                   or (t.kind in ('next_action', 'follow_up')
                       and coalesce(t.data -> 'to' ->> 'on', t.data ->> 'follow_up_on') is not null))
        ) st
        where p.status = 'MS' and p.lane = 'meeting'
          and p.meeting_at > now()
          and exists (select 1 from app.sales_meetings m
                       where m.person_id = p.id and m.state = 'booked'
                         and m.confirmed_at is not null and m.at > now())
          and p.follow_up_on is not null
          and p.follow_up_on <= (now() at time zone z.tz)::date
          -- Set after the move: the rep's own, left alone.
          and not (mv.moved_at is not null and st.set_at is not null and st.set_at > mv.moved_at)
    ),
    moved as (
        update app.sales_people p
           set follow_up_on = t.after_day, follow_up_time = null, follow_up_action = 'call',
               waiting_for = null, updated_at = now()
          from targets t
         where p.id = t.id
           -- Re-checked on the row itself: a change the api commits meanwhile wins.
           and p.status = 'MS' and p.lane = 'meeting'
           and p.follow_up_on is not distinct from t.was_on
        returning p.id
    )
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select t.studio_id, t.id, now(), null, 'next_action',
           'Next action: call on ' || to_char(t.after_day, 'Dy FMDD Mon')
               || ' to log how the meeting went',
           jsonb_build_object('rule', 'ms_overdue_next_action',
                              'reason', 'ms_overdue_next_action',
                              'no_call', true,
                              'follow_up_on', t.after_day, 'follow_up_action', 'call',
                              'was_follow_up_on', t.was_on,
                              'was_follow_up_action', t.was_action)
    from targets t
    join moved m on m.id = t.id;
    get diagnostics n = row_count;
    perform set_config('xp.ms_overdue', n || ' overdue next actions moved after the meeting', false);
end
$overdue$;
select current_setting('xp.ms_overdue');
