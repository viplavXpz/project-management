-- Numbers for judging each rep (the owner's plan of 29 Dec 2026). Expand-only: the release before
-- keeps working on it (no table or column changes; `app.sales_numbers_core` keeps its signature
-- and grants; every other function is new). Locks are waited for at most 3 s. Re-runnable.
--
-- 1. Team numbers count calls as My numbers does (fix first, 1): the counted call records, and
--    one call for each lead whose status a rep changed on a day with no call record of theirs to
--    it (dialled from their own phone), answered unless the day's last such status is NR or NC.
--    The same changes are left out as in `app.sales_rep_calls` (0144): a status removed or moved
--    to another lane, an Undo, a bulk change, a status with no call (an import, a rule).
-- 2. A discovery call done (a move to DC) and an onboarding are credited to the rep who booked
--    the lead (fix first, 2): the latest move to MS before it (`app.sales_booker`), else the
--    lead's `sdr_id`, else whoever made the change, as before.
-- 3. The report of the 29 Dec plan, read through definer functions that allow the team's numbers
--    with `sales.numbers` / `sales.see_all` and a rep's own numbers otherwise
--    (`app.sales_numbers_scope`):
--    - `app.sales_numbers_report`: calls, conversations, bookings and what came of them, and
--      follow-ups, by rep and week (grouping sets);
--    - `app.sales_numbers_overdue`: next actions past their date now;
--    - `app.sales_numbers_given`: leads given to a rep and when the rep first called them;
--    - `app.sales_numbers_calendars`: the reps' day settings, for their working days;
--    - `app.sales_numbers_old_leads` and `app.sales_numbers_old_notes`: the older period, from
--      lead statuses and old-CRM notes (approximate).

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 0. Helpers
------------------------------------------------------------------------------------------

-- The rep who booked the lead as of `p_before`: who made its latest move to MS (a status or a
-- call entry, not a re-save at MS, a bulk change, an Undo or an import). Plain SQL with no
-- settings, as `app.sales_reached_dc`; the (person_id, at) index serves it.
create or replace function app.sales_booker(p_person uuid, p_before timestamptz)
returns uuid
language sql stable
as $$
    select e.actor_id from app.sales_timeline e
    where e.person_id = p_person and e.at <= p_before
      and e.kind in ('status', 'call')
      and e.data ->> 'to' = 'MS'
      and (e.data ->> 'from') is distinct from 'MS'
      and e.actor_id is not null
      and not (e.data ?| array['bulk', 'undo_of', 'import'])
    order by e.at desc, e.id desc
    limit 1
$$;
revoke all on function app.sales_booker(uuid, timestamptz) from public;
grant execute on function app.sales_booker(uuid, timestamptz) to xp_app;

-- Whose numbers the context may read: with `sales.numbers` or `sales.see_all`, the rep and
-- market asked for (null: everyone, every market); with only `sales.use`, their own, every
-- market. No row: none (another studio, or no sales grant).
create or replace function app.sales_numbers_scope(p_studio uuid, p_rep uuid, p_market text)
returns table (rep uuid, market text)
language sql stable
set search_path = app, pg_temp
as $$
    select case when s.team then p_rep else s.me end,
           case when s.team then p_market end
    from (select app.sales_has_cap('sales.numbers') or app.sales_sees_all() as team,
                 app.sales_has_cap('sales.use') as uses,
                 app.current_user_id() as me) s
    where p_studio = app.sales_studio_id()
      and (s.team or (s.uses and s.me is not null))
$$;
revoke all on function app.sales_numbers_scope(uuid, uuid, text) from public;
grant execute on function app.sales_numbers_scope(uuid, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 1 and 2. Team numbers (copied from 0141; the `dialled` / `changed` / `by_phone` calls and the
-- booker's credit in `tl` are new)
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
    dialled as materialized (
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
    -- New (fix first, 1): a status changed by a rep with no call record of theirs that day.
    changed as (
        select t.actor_id as rep_id, t.person_id, t.data ->> 'to' as status, t.at, t.id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from app.sales_timeline t
        left join zones z on z.rep_id = t.actor_id
        where t.studio_id = $1 and t.kind = 'status' and t.actor_id is not null
          and t.data ->> 'to' is not null
          -- An onboarding (status CO, set by Onboard) is not a call.
          and t.data ->> 'to' <> 'CO'
          and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call', 'bulk']
          and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
          and ($5::uuid is null or t.actor_id = $5::uuid)
    ),
    by_phone as (
        select distinct on (s.rep_id, s.d, s.person_id)
               s.rep_id, s.person_id,
               case when s.status in ('NR', 'NC') then 'no_answer' else 'answered' end as result,
               null::int as talk_s, s.d
        from changed s
        where not exists (select 1 from dialled x
                          where x.rep_id = s.rep_id and x.d = s.d and x.person_id = s.person_id)
        order by s.rep_id, s.d, s.person_id, s.at desc, s.id desc
    ),
    calls as (
        select rep_id, person_id, result, talk_s, d from dialled
        union all
        select rep_id, person_id, result, talk_s, d from by_phone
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
               cr.rep_id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        left join app.companies co on co.id = p.company_id
        left join app.company_sales cs on cs.company_id = p.company_id
        -- New (fix first, 2): a discovery call done and an onboarding are the booker's.
        cross join lateral (
            select case when t.kind = 'onboarded' or t.data ->> 'to' = 'DC'
                        then coalesce(app.sales_booker(t.person_id, t.at), p.sdr_id,
                                      t.actor_id, p.owner_id)
                        else coalesce(t.actor_id, p.owner_id)
                   end as rep_id
        ) cr
        left join zones z on z.rep_id = cr.rep_id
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
          and ($5::uuid is null or cr.rep_id = $5::uuid)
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

------------------------------------------------------------------------------------------
-- 3a. The report: per (rep, week), rep, week, all, and market (`g` is
-- grouping(rep_id, wk, km): 1 rep and week, 3 rep, 5 week, 7 all, 6 market). Dates are each
-- rep's own (their "day.rep" zone).
--
-- - calls / connected: counted call records and the status changes with no call record, as
--   My numbers counts them (1. above); people_called: different (day, lead);
--   leads_connected: different leads with a connected call.
-- - booked: moves to MS (as team numbers' meetings), by who made them; leads_booked: different
--   leads booked with a connected call of the same rep the same day (so it never exceeds
--   leads_connected).
-- - held: of those bookings, the lead later reached DC (or DC irrelevant, onboarded) before
--   it was booked again; past_*: bookings whose meeting time has passed (`p_now`), or that
--   already have a result; past_no_shows: of those, set to NS and not held.
-- - fu_due / fu_on_time: next actions dated in the period. A next action is done when an
--   outcome or a next-action entry replaces it (its `before.follow_up_on`, or
--   `from.on`), on time when that was on or before its date, by the rep who did it; one still
--   open past its date (before `p_today`) is due and not on time, the owner's.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_report(p_studio uuid, p_from date, p_to date,
                                                    p_now timestamptz, p_today date,
                                                    p_rep uuid, p_market text)
returns table (
    g int, rep_id uuid, wk date, km text,
    calls bigint, connected bigint, people_called bigint, leads_connected bigint,
    booked bigint, leads_booked bigint, held bigint, past_booked bigint, past_held bigint,
    past_no_shows bigint, fu_due bigint, fu_on_time bigint
)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with pr as materialized (select * from app.sales_numbers_scope(p_studio, p_rep, p_market)),
    zones as materialized (
        select u.id as rep_id,
               coalesce((select n.name from pg_timezone_names n where n.name = s.value ->> 'time_zone'),
                        'Asia/Kolkata') as tz
        from app.users u
        left join app.sales_rep_settings s
               on s.user_id = u.id and s.key = 'day.rep' and s.studio_id = u.studio_id
        where u.studio_id = p_studio
    ),
    dialled as materialized (
        select c.rep_id, c.person_id,
               (c.started_at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d,
               coalesce(c.result = 'answered', false) as answered
        from pr
        cross join app.sales_calls c
        left join zones z on z.rep_id = c.rep_id
        where c.studio_id = p_studio and c.direction = 'out' and c.counted
          and c.rep_id is not null
          and (pr.rep is null or c.rep_id = pr.rep)
          and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
    ),
    changed as (
        select t.actor_id as rep_id, t.person_id, t.data ->> 'to' as status, t.at, t.id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from pr
        cross join app.sales_timeline t
        left join zones z on z.rep_id = t.actor_id
        where t.studio_id = p_studio and t.kind = 'status' and t.actor_id is not null
          and t.data ->> 'to' is not null
          -- An onboarding (status CO, set by Onboard) is not a call.
          and t.data ->> 'to' <> 'CO'
          and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call', 'bulk']
          and (pr.rep is null or t.actor_id = pr.rep)
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
    ),
    by_phone as (
        select distinct on (s.rep_id, s.d, s.person_id)
               s.rep_id, s.person_id, s.d, s.status not in ('NR', 'NC') as answered
        from changed s
        where not exists (select 1 from dialled x
                          where x.rep_id = s.rep_id and x.d = s.d and x.person_id = s.person_id)
        order by s.rep_id, s.d, s.person_id, s.at desc, s.id desc
    ),
    calls as materialized (
        select x.rep_id, x.person_id, x.d, x.answered
        from (select rep_id, person_id, d, answered from dialled
              union all
              select rep_id, person_id, d, answered from by_phone) x
        where x.d between p_from and p_to
    ),
    booked as (
        select t.actor_id as rep_id, t.person_id, t.at, t.id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from pr
        cross join app.sales_timeline t
        left join zones z on z.rep_id = t.actor_id
        where t.studio_id = p_studio and t.kind in ('status', 'call')
          and t.data ->> 'to' = 'MS'
          and (t.data ->> 'from') is distinct from 'MS'
          and t.actor_id is not null
          and not (t.data ? 'rule')
          and not (t.data ?| array['bulk', 'undo_of', 'import'])
          and (pr.rep is null or t.actor_id = pr.rep)
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and not app.sales_reached_dc(t.person_id, t.at)
    ),
    bookings as (
        select b.rep_id, b.person_id, b.d, b.at,
               coalesce(r.held, false) as held,
               coalesce(r.no_show, false) and not coalesce(r.held, false) as no_show,
               m.meeting_at
        from booked b
        -- The lead's next booking, which ends this one.
        cross join lateral (
            select min(e.at) as at from app.sales_timeline e
            where e.person_id = b.person_id and e.at > b.at
              and e.kind in ('status', 'call') and e.data ->> 'to' = 'MS'
              and (e.data ->> 'from') is distinct from 'MS'
              and not (e.data ?| array['bulk', 'undo_of'])
        ) nx
        cross join lateral (
            select bool_or(e.kind = 'onboarded'
                           or e.data ->> 'to' in ('DC', 'DC_IRRELEVANT', 'CO')) as held,
                   bool_or(e.data ->> 'to' = 'NS') as no_show
            from app.sales_timeline e
            where e.person_id = b.person_id and e.at > b.at
              and (nx.at is null or e.at < nx.at)
              and e.kind in ('status', 'call', 'onboarded')
              and not (e.data ?| array['bulk', 'undo_of'])
        ) r
        -- The meeting's time: the latest one saved at MS for this booking (a re-save moves it).
        left join lateral (
            select (e.data ->> 'meeting_at')::timestamptz as meeting_at
            from app.sales_timeline e
            where e.person_id = b.person_id and e.at >= b.at
              and (nx.at is null or e.at < nx.at)
              and e.kind in ('status', 'call') and e.data ->> 'to' = 'MS'
              and e.data ->> 'meeting_at' is not null
            order by e.at desc, e.id desc
            limit 1
        ) m on true
        where b.d between p_from and p_to
    ),
    fu_acts as (
        select t.person_id, t.actor_id, t.at, t.id,
               (case when t.kind = 'next_action' then t.data -> 'from' ->> 'on'
                     else t.data -> 'before' ->> 'follow_up_on' end)::date as due
        from app.sales_timeline t
        where t.studio_id = p_studio and t.kind in ('status', 'call', 'next_action')
          and t.actor_id is not null
          and not (t.data ? 'rule')
          and not (t.data ?| array['bulk', 'undo_of', 'import'])
    ),
    fu_first as (
        select distinct on (a.person_id, a.due) a.person_id, a.due, a.actor_id, a.at
        from fu_acts a
        where a.due between p_from and p_to
        order by a.person_id, a.due, a.at, a.id
    ),
    fu_rows as (
        select f.actor_id as rep_id, f.person_id, f.due as d,
               (f.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date <= f.due as on_time
        from fu_first f
        left join zones z on z.rep_id = f.actor_id
        union all
        select p.owner_id, p.id, p.follow_up_on, false
        from app.sales_people p
        where p.studio_id = p_studio and p.owner_id is not null
          and p.follow_up_on between p_from and p_to and p.follow_up_on < p_today
          and p.lane <> 'closed' and p.parked_at is null
          and not exists (select 1 from fu_first f
                          where f.person_id = p.id and f.due = p.follow_up_on)
    ),
    ev as (
        select 'call'::text as ev, c.rep_id, c.person_id, c.d, c.answered,
               false as held, false as past, false as no_show, false as conn, false as on_time
        from calls c
        union all
        select 'book', b.rep_id, b.person_id, b.d, false,
               b.held, (b.held or b.no_show or coalesce(b.meeting_at, b.at) <= p_now),
               b.no_show,
               exists (select 1 from calls x
                       where x.rep_id = b.rep_id and x.person_id = b.person_id
                         and x.d = b.d and x.answered),
               false
        from bookings b
        union all
        select 'fu', f.rep_id, f.person_id, f.d, false, false, false, false, false, f.on_time
        from fu_rows f
    ),
    evm as (
        select e.*, date_trunc('week', e.d::timestamp)::date as wk, coalesce(p.market, '') as km
        from pr
        cross join ev e
        left join app.sales_people p on p.id = e.person_id
        where e.rep_id is not null
          and (pr.rep is null or e.rep_id = pr.rep)
          and (pr.market is null or p.market = pr.market)
    )
    select grouping(m.rep_id, m.wk, m.km)::int,
           m.rep_id, m.wk, m.km,
           count(*) filter (where m.ev = 'call'),
           count(*) filter (where m.ev = 'call' and m.answered),
           count(distinct (m.rep_id, m.d, m.person_id))
               filter (where m.ev = 'call' and m.person_id is not null),
           count(distinct m.person_id) filter (where m.ev = 'call' and m.answered),
           count(*) filter (where m.ev = 'book'),
           count(distinct m.person_id) filter (where m.ev = 'book' and m.conn),
           count(*) filter (where m.ev = 'book' and m.held),
           count(*) filter (where m.ev = 'book' and m.past),
           count(*) filter (where m.ev = 'book' and m.past and m.held),
           count(*) filter (where m.ev = 'book' and m.past and m.no_show),
           count(*) filter (where m.ev = 'fu'),
           count(*) filter (where m.ev = 'fu' and m.on_time)
    from evm m
    group by grouping sets ((m.rep_id, m.wk), (m.rep_id), (m.wk), (), (m.km))
$$;
revoke all on function app.sales_numbers_report(uuid, date, date, timestamptz, date, uuid, text) from public;
grant execute on function app.sales_numbers_report(uuid, date, date, timestamptz, date, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3b. Next actions past their date now, by owner (open leads, not parked), as My numbers'
-- overdue (`app.sales_rep_due`), on `p_today`.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_overdue(p_studio uuid, p_today date, p_rep uuid,
                                                     p_market text)
returns table (rep_id uuid, overdue bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.owner_id, count(*)
    from app.sales_numbers_scope(p_studio, p_rep, p_market) pr
    cross join app.sales_people p
    where p.studio_id = p_studio and p.owner_id is not null
      and (pr.rep is null or p.owner_id = pr.rep)
      and (pr.market is null or p.market = pr.market)
      and p.lane <> 'closed' and p.parked_at is null and p.follow_up_on < p_today
    group by p.owner_id
$$;
revoke all on function app.sales_numbers_overdue(uuid, date, uuid, text) from public;
grant execute on function app.sales_numbers_overdue(uuid, date, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3c. Leads given to a rep on their dates p_from..p_to (an owner entry to them; not the hand-off
-- of a lead that has reached DC to the closer), with the rep's date of their first call to it
-- since: a call record of theirs, or a status they changed (as 1. counts calls). Null: not
-- called yet.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_given(p_studio uuid, p_from date, p_to date,
                                                   p_rep uuid, p_market text)
returns table (rep_id uuid, given_on date, first_called_on date)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with pr as materialized (select * from app.sales_numbers_scope(p_studio, p_rep, p_market)),
    zones as materialized (
        select u.id as rep_id,
               coalesce((select n.name from pg_timezone_names n where n.name = s.value ->> 'time_zone'),
                        'Asia/Kolkata') as tz
        from app.users u
        left join app.sales_rep_settings s
               on s.user_id = u.id and s.key = 'day.rep' and s.studio_id = u.studio_id
        where u.studio_id = p_studio
    ),
    given as (
        select (t.data ->> 'to')::uuid as rep_id, t.person_id, t.at
        from pr
        cross join app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        where t.studio_id = p_studio and t.kind = 'owner'
          and t.data ->> 'to' is not null
          and (t.data ->> 'from') is distinct from (t.data ->> 'to')
          and (pr.rep is null or t.data ->> 'to' = pr.rep::text)
          and (pr.market is null or p.market = pr.market)
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and not app.sales_reached_dc(t.person_id, t.at)
    )
    select g.rep_id,
           (g.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date,
           (least(
               (select min(c.started_at) from app.sales_calls c
                where c.person_id = g.person_id and c.rep_id = g.rep_id
                  and c.direction = 'out' and c.started_at >= g.at),
               (select min(t.at) from app.sales_timeline t
                where t.person_id = g.person_id and t.actor_id = g.rep_id
                  and t.kind = 'status' and t.at >= g.at
                  and not t.data ?| array['removed', 'lane_changed', 'undo_of', 'no_call', 'bulk'])
           ) at time zone coalesce(z.tz, 'Asia/Kolkata'))::date
    from given g
    left join zones z on z.rep_id = g.rep_id
    where (g.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date between p_from and p_to
$$;
revoke all on function app.sales_numbers_given(uuid, date, date, uuid, text) from public;
grant execute on function app.sales_numbers_given(uuid, date, date, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3d. The reps' "day.rep" and "day.away" settings (null: none saved), for those whose numbers
-- the context may read: their working days are counted from them.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_calendars(p_studio uuid, p_reps uuid[])
returns table (rep_id uuid, day jsonb, away jsonb)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select r.id,
           (select s.value from app.sales_rep_settings s
            where s.studio_id = p_studio and s.user_id = r.id and s.key = 'day.rep'),
           (select s.value from app.sales_rep_settings s
            where s.studio_id = p_studio and s.user_id = r.id and s.key = 'day.away')
    from unnest(p_reps) as r (id)
    where app.sales_rep_numbers_allowed(p_studio, r.id)
$$;
revoke all on function app.sales_numbers_calendars(uuid, uuid[]) from public;
grant execute on function app.sales_numbers_calendars(uuid, uuid[]) to xp_app;

------------------------------------------------------------------------------------------
-- 3e. The older period (before exact numbers start), from lead statuses: one row per lead
-- with an old-CRM sign (a last call date or an old-CRM note), with what the API needs to say
-- whose it was and when it was last worked:
-- - owner_changed / first_owner: whether its owner changed since `p_since` (the 10 Dec
--   spreading) and the owner before the first such change (owner entries keep the old one);
-- - owner_id: its owner now;
-- - last_call_at, last_note_at: its last call date and its latest old-CRM note;
-- - status, lane: its status when exact numbers started (`p_cutover`: the `from` of its first
--   status change at or after it), else now, and that status's lane.
-- A rep alone gets the leads that were theirs by that rule.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_old_leads(p_studio uuid, p_since timestamptz,
                                                       p_cutover timestamptz, p_rep uuid,
                                                       p_market text)
returns table (owner_changed boolean, first_owner uuid, owner_id uuid,
               last_call_at timestamptz, last_note_at timestamptz, status text, lane text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select fo.found is not null, fo.from_owner, p.owner_id, p.last_call_at, nt.at,
           coalesce(st.status, p.status),
           case when st.status is null then p.lane
                else coalesce((select s.lane from app.sales_statuses s
                               where s.studio_id = p_studio and s.code = st.status), p.lane)
           end
    from app.sales_numbers_scope(p_studio, p_rep, p_market) pr
    cross join app.sales_people p
    left join lateral (
        select max(n.at) as at from app.sales_timeline n
        where n.person_id = p.id and n.kind = 'note' and n.data ->> 'from' = 'twenty'
    ) nt on true
    left join lateral (
        select true as found, (o.data ->> 'from')::uuid as from_owner
        from app.sales_timeline o
        where o.person_id = p.id and o.kind = 'owner' and o.at >= p_since
          and (o.data ->> 'from') is distinct from (o.data ->> 'to')
        order by o.at, o.id
        limit 1
    ) fo on true
    left join lateral (
        select e.data ->> 'from' as status
        from app.sales_timeline e
        where e.person_id = p.id and e.kind in ('status', 'call') and e.at >= p_cutover
          and e.data ? 'to' and e.data ->> 'from' is not null
        order by e.at, e.id
        limit 1
    ) st on true
    where p.studio_id = p_studio
      and (pr.market is null or p.market = pr.market)
      and (p.last_call_at is not null or nt.at is not null)
      and (pr.rep is null
           or (case when fo.found is not null then fo.from_owner else p.owner_id end) = pr.rep)
$$;
revoke all on function app.sales_numbers_old_leads(uuid, timestamptz, timestamptz, uuid, text) from public;
grant execute on function app.sales_numbers_old_leads(uuid, timestamptz, timestamptz, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3f. Old-CRM notes by month (IST) and author, on the IST days p_from..p_to, none after
-- `p_now` (a future-dated note is left out). A rep alone gets their own.
------------------------------------------------------------------------------------------
create or replace function app.sales_numbers_old_notes(p_studio uuid, p_from date, p_to date,
                                                       p_now timestamptz, p_rep uuid,
                                                       p_market text)
returns table (month date, actor_id uuid, n bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select date_trunc('month', (n.at at time zone 'Asia/Kolkata'))::date, n.actor_id, count(*)
    from app.sales_numbers_scope(p_studio, p_rep, p_market) pr
    cross join app.sales_timeline n
    join app.sales_people p on p.id = n.person_id
    where n.studio_id = p_studio and n.kind = 'note' and n.data ->> 'from' = 'twenty'
      and n.at <= p_now
      and n.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
      and n.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
      and (n.at at time zone 'Asia/Kolkata')::date between p_from and p_to
      and (pr.market is null or p.market = pr.market)
      and (pr.rep is null or n.actor_id = pr.rep)
    group by 1, 2
$$;
revoke all on function app.sales_numbers_old_notes(uuid, date, date, timestamptz, uuid, text) from public;
grant execute on function app.sales_numbers_old_notes(uuid, date, date, timestamptz, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- My numbers' calls: as in 0144, and an onboarding (status CO) is not a call, the same rule as
-- the team numbers above.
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
          and t.data ->> 'to' <> 'CO'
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
