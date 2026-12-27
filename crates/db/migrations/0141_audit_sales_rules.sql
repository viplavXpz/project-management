-- The 23 Dec audit's sales fixes (sdr #36, #37; D11). Expand-only: the release before keeps
-- working on it (it reads no new column, and the functions keep their signatures and grants).
--
-- 1. A call logged by hand that repeats an unanswered one to the same lead in the same half-day
--    (the rep's clock; morning until 13:00) is kept, with `counted = false`: at most one counted
--    try per lead per half-day (D11, the owner). Every count of dials leaves it out. A call made
--    through the portal always counts. Calls before this release all count.
-- 2. A status entry written by a bulk change carries `bulk` (from this release; the ones before
--    are found by their audit entry, below). Team numbers, My numbers and the board leave out
--    bulk entries and the entries an Undo wrote (`undo_of`), so a bulk change and its Undo add
--    nothing (sdr #36). Bulk MS, DC and CO are refused from this release.
-- 3. The cores below are copied exactly from 0139 (team numbers), 0135 (sales_rep_calls) and
--    0133 (sales_rep_results), each with only the marked lines added.
-- 4. A rep's calls made through the portal, for My numbers' "via portal" against "logged by hand"
--    (D11).
--
-- Round 4 (data #1): team numbers count a status entry only when the status changed, as the board
-- and `sales_rep_results` do: a re-save at MS or DC (a Book press on a lead at MS, a new DC date
-- in the table) is no second meeting or discovery call. Locks are waited for at most 3 s, so a
-- slow reader cannot stall the site behind this migration. Re-runnable.
--
-- Round 5:
-- - B17 (the owner, 26 Dec): booking a lead already at DC still sets MS, but a lead that already
--   reached DC counts no new "meeting booked", and setting it back to DC no second "discovery
--   call" (`app.sales_reached_dc`, used by the numbers below and the board).
-- - sdr #2: "With the Call button" counts what it says: calls through the portal's calling
--   (`browser`), and "Call from my phone" presses, which save their press key (`client_key`,
--   0093). Log outcome and a status set by hand save none, so they stay "Logged by hand".
--
-- Round 6:
-- - 2.1 (data #1): a lead that came in already at DC (an import, the Twenty copy) has no move to
--   DC on its history, so `app.sales_reached_dc` also takes an entry that leaves DC (`from` DC,
--   at or before the moment asked about, a bulk entry included): booking it counts no meeting.
-- - 2.3 (sdr #7): My numbers' "meetings booked" counts bookings, as the board and team numbers
--   do: booked, no-show, booked again is 2.
-- - 2.2 (sdr #3): `app.sales_rep_dials`, a rep's counted calls on their dates, for My numbers'
--   calls meter (the same calls as the board's and Today's).
--
-- Round 7:
-- - 3.1 (reg #1, data #5): the "left DC" clause of `app.sales_reached_dc` takes only the lead's
--   first sign of DC (an entry leaving DC with no move to DC of any kind before it: it came in at
--   DC), and never an Undo. An Undo of a bulk move to DC, or a mistaken bulk move to DC put back
--   by hand, no longer counts as "reached DC", so the lead's later booking counts its meeting.
-- - 3.3 (sdr #8): a status taken from a file in the import review is tagged `import` (and
--   `no_call`): team numbers, `sales_rep_results` and the board leave it out, so the importer
--   books no meeting and makes no call by merging a file.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. Counted calls
------------------------------------------------------------------------------------------
alter table app.sales_calls add column if not exists counted boolean not null default true;

------------------------------------------------------------------------------------------
-- 2. Bulk entries before this release: a bulk status change wrote, in one transaction, its
-- audit entry and one no-call status entry per lead, all by the same person at the same instant.
------------------------------------------------------------------------------------------
update app.sales_timeline t
   set data = t.data || '{"bulk": true}'::jsonb
  from app.audit_events a
 where a.action = 'sales.bulk_changed'
   and a.data -> 'change' ->> 'kind' = 'status'
   and a.studio_id = t.studio_id
   and a.actor_user_id = t.actor_id
   and a.at = t.at
   and t.kind = 'status'
   and t.data ? 'no_call'
   and not (t.data ? 'bulk');

------------------------------------------------------------------------------------------
-- 2b. Round 5 (B17): had the lead reached DC before `p_before`? A move to DC on its history (a
-- status or a call entry, not a re-save at DC, a bulk change or an Undo; an outcome undone on
-- its own is deleted). A move to MS or DC after that is no new meeting or discovery call.
-- Round 6 (2.1): or an entry that leaves DC, at or before `p_before` (the entry asked about
-- included, a bulk change included): the lead was at DC then, even one that came in at DC with
-- no move to it on its history (an import, the Twenty copy).
-- Round 7 (3.1): only such an entry with no move to DC of any kind (a bulk one, an Undo) before
-- it, which is the lead that came in at DC, and never an Undo: a bulk move to DC and its Undo
-- (`from` DC, `undo_of`) are no DC reached.
-- Plain SQL with no settings, so the planner inlines it; the (person_id, at) index serves it.
------------------------------------------------------------------------------------------
create or replace function app.sales_reached_dc(p_person uuid, p_before timestamptz)
returns boolean
language sql stable
as $$
    select exists (
        select 1 from app.sales_timeline e
        where e.person_id = p_person and e.at < p_before
          and e.kind in ('status', 'call')
          and e.data ->> 'to' = 'DC'
          and (e.data ->> 'from') is distinct from 'DC'
          and not (e.data ?| array['bulk', 'undo_of']))
    or exists (
        select 1 from app.sales_timeline e
        where e.person_id = p_person and e.at <= p_before
          and e.kind in ('status', 'call')
          and e.data ->> 'from' = 'DC'
          and not (e.data ? 'undo_of')
          and not exists (
              select 1 from app.sales_timeline b
              where b.person_id = p_person and b.at < e.at
                and b.kind in ('status', 'call')
                and b.data ->> 'to' = 'DC'))
$$;
revoke all on function app.sales_reached_dc(uuid, timestamptz) from public;
grant execute on function app.sales_reached_dc(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 3. The numbers (only `and c.counted`, the `bulk` / `undo_of` lines, round 4's check of a
-- status entry's `from` / `to`, round 5's `app.sales_reached_dc` lines, round 6's count of
-- bookings in `sales_rep_results` and round 7's `import` are new)
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_core(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid,
                                       p_market text)
returns table (
    k text, label text, dials bigint, people_called bigint, pickups bigint, talk_s bigint,
    meetings bigint, discovery_done bigint, onboarded bigint, not_going_ahead bigint, people bigint
)
language sql stable
set search_path = app, pg_temp
as $$
    with zones as (
        select u.id as rep_id,
               coalesce((select n.name from pg_timezone_names n where n.name = s.value ->> 'time_zone'),
                        'Asia/Kolkata') as tz
        from app.users u
        left join app.sales_rep_settings s
               on s.user_id = u.id and s.key = 'day.rep' and s.studio_id = u.studio_id
        where u.studio_id = $1
    ),
    calls as (
        select c.rep_id, c.person_id, c.result, c.talk_s,
               (c.started_at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from app.sales_calls c
        left join zones z on z.rep_id = c.rep_id
        where c.studio_id = $1 and c.direction = 'out'
          and c.started_at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
          and c.started_at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
          and ($5::uuid is null or c.rep_id = $5::uuid)
          and c.counted
    ),
    call_keyed as (
        select c.*,
               case split_part($4::text, ':', 1)
                   when 'rep' then coalesce(c.rep_id::text, '')
                   when 'list' then coalesce(p.list_id::text, '')
                   when 'segment' then coalesce(cs.segment, '')
                   when 'country' then coalesce(p.country::text, co.country::text, '')
                   else date_trunc('week', c.d::timestamp)::date::text
               end as k,
               case when $4::text like '%:market' then coalesce(p.market, '') else '' end as km
        from calls c
        left join app.sales_people p on p.id = c.person_id
        left join app.companies co on co.id = p.company_id
        left join app.company_sales cs on cs.company_id = p.company_id
        where c.d between $2::date and $3::date
          and ($6::text is null or p.market = $6::text)
    ),
    call_agg as (
        select k, km,
               count(*) as dials,
               count(distinct (rep_id, d, person_id)) filter (where person_id is not null) as people_called,
               count(*) filter (where result = 'answered') as pickups,
               coalesce(sum(talk_s), 0)::bigint as talk_s
        from call_keyed group by k, km
    ),
    tl as (
        select t.kind, t.data, t.person_id, p.company_id, p.list_id, p.country as pcountry,
               cs.segment, co.country as ccountry, p.market,
               coalesce(t.actor_id, p.owner_id) as rep_id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        left join app.companies co on co.id = p.company_id
        left join app.company_sales cs on cs.company_id = p.company_id
        left join zones z on z.rep_id = coalesce(t.actor_id, p.owner_id)
        where t.studio_id = $1
          and ((t.kind = 'status' and (t.data ->> 'from') is distinct from (t.data ->> 'to'))
               or t.kind = 'onboarded'
               or (t.kind = 'call' and (t.data ->> 'to') in ('MS', 'DC')
                   and (t.data ->> 'from') is distinct from (t.data ->> 'to'))
               or (t.kind = 'call' and coalesce(t.data ->> 'lost_reason', '') <> ''))
          and not (t.data ? 'rule')
          and not (t.data ?| array['bulk', 'undo_of', 'import'])
          and not (coalesce(t.data ->> 'to', '') in ('MS', 'DC')
                   and app.sales_reached_dc(t.person_id, t.at))
          and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
          and ($5::uuid is null or coalesce(t.actor_id, p.owner_id) = $5::uuid)
          and ($6::text is null or p.market = $6::text)
    ),
    tl_keyed as (
        select tl.*,
               case split_part($4::text, ':', 1)
                   when 'rep' then coalesce(tl.rep_id::text, '')
                   when 'list' then coalesce(tl.list_id::text, '')
                   when 'segment' then coalesce(tl.segment, '')
                   when 'country' then coalesce(tl.pcountry::text, tl.ccountry::text, '')
                   else date_trunc('week', tl.d::timestamp)::date::text
               end as k,
               case when $4::text like '%:market' then coalesce(tl.market, '') else '' end as km
        from tl
        where tl.d between $2::date and $3::date
    ),
    tl_agg as (
        select k, km,
               count(*) filter (where kind in ('status', 'call') and data ->> 'to' = 'MS') as meetings,
               count(*) filter (where kind in ('status', 'call') and data ->> 'to' = 'DC') as discovery_done,
               count(distinct coalesce(company_id, person_id)) filter (where kind = 'onboarded') as onboarded,
               count(*) filter (where kind in ('status', 'call') and coalesce(data ->> 'lost_reason', '') <> '') as not_going_ahead
        from tl_keyed group by k, km
    ),
    joined as (
        select coalesce(a.k, b.k) as k, coalesce(a.km, b.km) as km,
               coalesce(a.dials, 0) as dials, coalesce(a.people_called, 0) as people_called,
               coalesce(a.pickups, 0) as pickups, coalesce(a.talk_s, 0) as talk_s,
               coalesce(b.meetings, 0) as meetings, coalesce(b.discovery_done, 0) as discovery_done,
               coalesce(b.onboarded, 0) as onboarded, coalesce(b.not_going_ahead, 0) as not_going_ahead
        from call_agg a full join tl_agg b on a.k = b.k and a.km = b.km
    )
    select case when $4::text like '%:market' then j.k || '|' || j.km else j.k end,
           case split_part($4::text, ':', 1)
               when 'rep' then coalesce((select u.display_name from app.users u where u.id = nullif(j.k, '')::uuid), 'Nobody')
               when 'list' then coalesce((select l.name from app.sales_lists l where l.id = nullif(j.k, '')::uuid), 'No list')
               else case when j.k = '' then 'Unknown' else j.k end
           end as label,
           j.dials, j.people_called, j.pickups, j.talk_s,
           j.meetings, j.discovery_done, j.onboarded, j.not_going_ahead,
           case when split_part($4::text, ':', 1) = 'list' and j.k <> ''
                then (select count(*) from app.sales_people q
                      where q.studio_id = $1 and q.list_id = j.k::uuid
                        and ($6::text is null or q.market = $6::text)
                        and (j.km = '' or q.market = j.km))
           end as people
    from joined j
    order by case when split_part($4::text, ':', 1) = 'week' then j.k end, 2, j.k, j.km
$$;

create or replace function app.sales_numbers_reasons_core(p_studio uuid, p_from date, p_to date, p_rep uuid,
                                               p_market text)
returns table (reason text, n bigint)
language sql stable
set search_path = app, pg_temp
as $$
    with zones as (
        select u.id as rep_id,
               coalesce((select n.name from pg_timezone_names n where n.name = s.value ->> 'time_zone'),
                        'Asia/Kolkata') as tz
        from app.users u
        left join app.sales_rep_settings s
               on s.user_id = u.id and s.key = 'day.rep' and s.studio_id = u.studio_id
        where u.studio_id = $1
    )
    select t.data ->> 'lost_reason' as reason, count(*) as n
    from app.sales_timeline t
    join app.sales_people p on p.id = t.person_id
    left join zones z on z.rep_id = coalesce(t.actor_id, p.owner_id)
    where t.studio_id = $1
      and ((t.kind = 'status' and (t.data ->> 'from') is distinct from (t.data ->> 'to'))
           or (t.kind = 'call' and coalesce(t.data ->> 'lost_reason', '') <> ''))
      and coalesce(t.data ->> 'lost_reason', '') <> ''
      and not (t.data ? 'rule')
      and not (t.data ?| array['bulk', 'undo_of', 'import'])
      and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
      and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
      and (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date between $2::date and $3::date
      and ($4::uuid is null or coalesce(t.actor_id, p.owner_id) = $4::uuid)
      and ($5::text is null or p.market = $5::text)
    group by 1
    order by 2 desc, 1
$$;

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

create or replace function app.sales_rep_results(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns table (meetings_booked bigint, discovery_done bigint, onboarded bigint, no_shows bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as materialized (select app.sales_rep_tz(p_studio, p_rep) as tz),
    moves as (
        select t.person_id, p.company_id, t.kind, t.actor_id,
               case when t.kind in ('status', 'call')
                         and (t.data ->> 'from') is distinct from (t.data ->> 'to')
                         and not (coalesce(t.data ->> 'to', '') in ('MS', 'DC')
                                  and app.sales_reached_dc(t.person_id, t.at))
                    then t.data ->> 'to' end as reached,
               (p.sdr_id = p_rep or p.owner_id = p_rep) as theirs
        from z
        cross join app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and t.studio_id = p_studio and t.kind in ('status', 'call', 'onboarded')
          and not (t.data ?| array['bulk', 'undo_of', 'import'])
          and (t.actor_id = p_rep or p.sdr_id = p_rep or p.owner_id = p_rep)
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (t.at at time zone z.tz)::date between p_from and p_to
    )
    -- Round 6 (2.3): every booking counts, as on the board and in team numbers.
    select count(*) filter (where reached = 'MS' and actor_id = p_rep),
           count(distinct person_id) filter (where reached = 'DC' and theirs),
           count(distinct coalesce(company_id, person_id))
               filter (where (reached = 'CO' or kind = 'onboarded') and theirs),
           count(distinct person_id) filter (where reached = 'NS' and theirs)
    from moves
$$;

------------------------------------------------------------------------------------------
-- 4. A rep's outgoing calls started with the Call button on their dates p_from..p_to (D11):
-- through the portal's calling, or "Call from my phone" (a press key; round 5, sdr #2). The rest
-- of My numbers' calls were logged by hand (Log outcome, a status set by hand).
------------------------------------------------------------------------------------------
create or replace function app.sales_rep_portal_calls(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as materialized (select app.sales_rep_tz(p_studio, p_rep) as tz)
    select count(*)
    from z
    cross join app.sales_calls c
    where app.sales_rep_numbers_allowed(p_studio, p_rep)
      and c.studio_id = p_studio and c.rep_id = p_rep and c.direction = 'out'
      and (c.source = 'browser' or (c.source = 'phone' and c.client_key is not null))
      and c.counted
      and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
      and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
      and (c.started_at at time zone z.tz)::date between p_from and p_to
$$;
revoke all on function app.sales_rep_portal_calls(uuid, uuid, date, date) from public;
grant execute on function app.sales_rep_portal_calls(uuid, uuid, date, date) to xp_app;

------------------------------------------------------------------------------------------
-- 5. Round 6 (2.2): a rep's counted outgoing calls on their dates p_from..p_to, for My numbers'
-- calls meter: the same calls the team board's `dials_today` and Today's meter count.
------------------------------------------------------------------------------------------
create or replace function app.sales_rep_dials(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as materialized (select app.sales_rep_tz(p_studio, p_rep) as tz)
    select count(*)
    from z
    cross join app.sales_calls c
    where app.sales_rep_numbers_allowed(p_studio, p_rep)
      and c.studio_id = p_studio and c.rep_id = p_rep and c.direction = 'out'
      and c.counted
      and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
      and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
      and (c.started_at at time zone z.tz)::date between p_from and p_to
$$;
revoke all on function app.sales_rep_dials(uuid, uuid, date, date) from public;
grant execute on function app.sales_rep_dials(uuid, uuid, date, date) to xp_app;
