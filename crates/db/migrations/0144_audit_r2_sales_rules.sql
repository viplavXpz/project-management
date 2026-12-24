-- Round 2 of the 23 Dec audit: sales rules (area 2). Expand-only: the release before keeps
-- working on it (no new column; the one function keeps its signature and grants). Locks are
-- waited for at most 3 s, so a slow reader cannot stall the site behind this migration.
--
-- A correction to 0141's header (D11): a repeated miss logged by hand is uncounted in the
-- half-day on the LEAD's clock (its time zone, else its country's), not the rep's, the same clock
-- its tries are counted on; the first miss may have been logged by hand or made through the
-- portal (data #2, sdr #11).
--
-- 1. Bulk status entries written before #54 (data #1): 0141 found them only when they carried
--    `no_call`, which the bulk change wrote only from #54 on. Every status entry written with a
--    bulk status change's audit entry (same studio, person and instant) is tagged `bulk` and
--    `no_call`, so team Numbers, the board and My numbers leave it out. Idempotent: run the same
--    UPDATE once more after the deploy, for bulk changes the release before made meanwhile.
-- 2. My numbers' calls (`sales_rep_calls`) leave out `bulk` entries as well: copied exactly from
--    0141, with only `'bulk'` added to the list.
-- 3. Qualified leads the old rule parked (sdr #6): an open lead at a status that counts no tries
--    (anything but UNKNOWN, FU, NR and NC) is out of Parked, with its tries back to 0. Nothing
--    would ever move it on: the reshuffle now refuses a qualified lead.
-- 4. Qualified leads the old rule moved to another SDR (B2, the owner, 24 Dec: back
--    automatically): an open qualified lead still with the rep the rule moved it to goes back to
--    the rep it was moved from, when that rep is still active, with an Owner entry on its history
--    and an audit entry (`sales.owner_changed`, reason `moved_back`). Live had none on 23 Dec.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Bulk entries before #54
------------------------------------------------------------------------------------------
update app.sales_timeline t
   set data = t.data || '{"bulk": true, "no_call": true}'::jsonb
  from app.audit_events a
 where a.action = 'sales.bulk_changed'
   and a.data -> 'change' ->> 'kind' = 'status'
   and a.studio_id = t.studio_id
   and a.actor_user_id = t.actor_id
   and a.at = t.at
   and t.kind = 'status'
   and not (t.data ? 'bulk' and t.data ? 'no_call');

------------------------------------------------------------------------------------------
-- 2. My numbers' calls (only `'bulk'` is new)
------------------------------------------------------------------------------------------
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
          and c.counted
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
          and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call', 'bulk']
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

------------------------------------------------------------------------------------------
-- 3. Qualified leads the old rule parked
------------------------------------------------------------------------------------------
update app.sales_people
   set parked_at = null, tries = 0
 where lane <> 'closed'
   and status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
   and (parked_at is not null or tries <> 0);

------------------------------------------------------------------------------------------
-- 4. Qualified leads the old rule moved: back to their rep
------------------------------------------------------------------------------------------
with moved as (
    -- Each lead's latest move by the rule.
    select distinct on (p.id)
           p.id as person_id, p.studio_id, p.company_id, p.owner_id,
           (a.data ->> 'from')::uuid as back_to,
           (a.data ->> 'to')::uuid as moved_to
    from app.sales_people p
    join app.audit_events a
      on a.studio_id = p.studio_id and a.target_id = p.id
     and a.action = 'sales.owner_changed' and a.target_type = 'sales_person'
     and a.data ->> 'reason' = 'no_answer'
    where p.reshuffled_at is not null
      and p.lane <> 'closed'
      and p.status <> all (array['UNKNOWN', 'FU', 'NR', 'NC'])
    order by p.id, a.at desc, a.id desc
),
back as (
    select m.person_id, m.studio_id, m.company_id, m.moved_to, m.back_to,
           u.display_name as back_name,
           coalesce(n.display_name, 'a former rep') as moved_name
    from moved m
    join app.users u
      on u.id = m.back_to and u.studio_id = m.studio_id and u.status = 'active'
    left join app.users n on n.id = m.moved_to
    -- Still with the rep the rule gave it to (nobody has moved it since).
    where m.owner_id = m.moved_to
),
moved_back as (
    update app.sales_people p
       set owner_id = b.back_to, reshuffled_at = null, parked_at = null, tries = 0,
           next_try_at = null, updated_at = now()
      from back b
     where p.id = b.person_id
    returning b.person_id, b.studio_id, b.company_id, b.moved_to, b.back_to, b.back_name,
              b.moved_name
),
entries as (
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data, ref_id)
    select studio_id, person_id, now(), null, 'owner',
           'Moved back from ' || moved_name || ' to ' || back_name
               || ': a qualified lead stays with its rep',
           jsonb_build_object('from', moved_to, 'to', back_to, 'company_id', company_id,
                              'reason', 'moved_back'),
           company_id
    from moved_back
    returning 1
)
insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select studio_id, null, 'sales.owner_changed', 'sales_person', person_id,
       jsonb_build_object('from', moved_to, 'to', back_to, 'reason', 'moved_back',
                          'person_id', person_id),
       now()
from moved_back;
