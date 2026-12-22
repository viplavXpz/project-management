-- My numbers: a status change that was no call with the lead is not counted as one (22 Dec 2026).
--
-- Since 22 Dec a status set by hand on one lead is saved as a call from the rep's phone, with its
-- own call record. A change saved with no call (a bulk change, closing parked leads, a hand-set
-- status on a lead with no number or with a call already on record, an answered status picked
-- again) carries `no_call` in its history entry; app.sales_rep_calls leaves it out. Changes
-- written before this release carry no marker and count as before.
--
-- Expand-only: the release before writes no marker, which this function reads as before.

create or replace function app.sales_rep_calls(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns table (d date, person_id uuid, answered boolean, talk_s int, outcome text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as materialized (select app.sales_rep_tz(p_studio, p_rep) as tz),
    dialled as (
        select (c.started_at at time zone z.tz)::date as d, c.person_id,
               coalesce(c.result = 'answered', false) as answered, c.talk_s,
               t.data ->> 'to' as outcome
        from z
        cross join app.sales_calls c
        left join app.sales_timeline t on t.id = c.timeline_id and t.studio_id = c.studio_id
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and c.studio_id = p_studio and c.rep_id = p_rep and c.direction = 'out'
          -- Padded a day each side so the (studio, rep, started_at) index serves any zone.
          and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (c.started_at at time zone z.tz)::date between p_from and p_to
    ),
    changed as (
        select (t.at at time zone z.tz)::date as d, t.person_id, t.data ->> 'to' as status,
               t.at, t.id
        from z
        cross join app.sales_timeline t
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and t.studio_id = p_studio and t.kind = 'status' and t.actor_id = p_rep
          and t.data ->> 'to' is not null
          and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call']
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (t.at at time zone z.tz)::date between p_from and p_to
    ),
    by_phone as (
        select distinct on (s.d, s.person_id)
               s.d, s.person_id, s.status not in ('NR', 'NC') as answered,
               null::int as talk_s, s.status as outcome
        from changed s
        where not exists (select 1 from dialled x where x.d = s.d and x.person_id = s.person_id)
        order by s.d, s.person_id, s.at desc, s.id desc
    )
    select * from dialled
    union all
    select * from by_phone
$$;
revoke all on function app.sales_rep_calls(uuid, uuid, date, date) from public;
grant execute on function app.sales_rep_calls(uuid, uuid, date, date) to xp_app;
