-- A rep's own numbers, and "Booked by me". Expand-only: the previous release keeps working.

------------------------------------------------------------------------------------------
-- 1. Booked by me: read, never write
------------------------------------------------------------------------------------------
-- When a lead reaches DC it goes to the closer; `sdr_id` keeps the rep who booked it. That
-- rep may read the lead again, only inside a transaction that asks for it AND is READ ONLY.
-- Other tables' policies (timeline, calls, phones, attachments) follow the person, so a
-- plain select policy would have let the rep write to them; the read-only condition means
-- Postgres refuses every write made while this policy shows a row.
create policy booked_read on app.sales_people as permissive for select to xp_app
    using ((select current_setting('xp.sales_booked', true)) = 'on'
           and (select current_setting('transaction_read_only')) = 'on'
           and studio_id = (select app.sales_studio_id())
           and sdr_id in (select app.sales_visible_owner_ids()));

-- The booked lead's company, for its name. The subquery runs under the people policies.
create policy booked_read on app.companies as permissive for select to xp_app
    using ((select current_setting('xp.sales_booked', true)) = 'on'
           and (select current_setting('transaction_read_only')) = 'on'
           and studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p
                       where p.company_id = companies.id
                         and p.sdr_id = (select app.current_user_id())));

create index sales_people_sdr_idx on app.sales_people (studio_id, sdr_id) where sdr_id is not null;

------------------------------------------------------------------------------------------
-- 2. One rep's numbers
------------------------------------------------------------------------------------------
-- Definer functions: a lead that went to the closer (or was reshuffled) is hidden from the
-- rep by row-level security, but the calls they made to it are still their work.

-- May the context user read p_rep's numbers in p_studio: their own with sales.use, anyone's
-- with sales.numbers or sales.see_all.
create function app.sales_rep_numbers_allowed(p_studio uuid, p_rep uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(p_studio = app.sales_studio_id()
                    and (app.sales_has_cap('sales.numbers') or app.sales_has_cap('sales.see_all')
                         or (app.sales_has_cap('sales.use') and p_rep = app.current_user_id())),
                    false)
$$;
revoke all on function app.sales_rep_numbers_allowed(uuid, uuid) from public;
grant execute on function app.sales_rep_numbers_allowed(uuid, uuid) to xp_app;

-- The rep's zone ("day.rep", Asia/Kolkata when none or unknown). Asked by the functions below.
create function app.sales_rep_tz(p_studio uuid, p_rep uuid) returns text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce((select n.name from app.sales_rep_settings s
                     join pg_timezone_names n on n.name = s.value ->> 'time_zone'
                     where s.studio_id = p_studio and s.user_id = p_rep and s.key = 'day.rep'),
                    'Asia/Kolkata')
$$;
revoke all on function app.sales_rep_tz(uuid, uuid) from public;
grant execute on function app.sales_rep_tz(uuid, uuid) to xp_app;

-- The rep's zone and calls-a-day target (null: the default).
create function app.sales_rep_day(p_studio uuid, p_rep uuid)
returns table (tz text, target int)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_rep_tz(p_studio, p_rep),
           (select (s.value ->> 'target')::int from app.sales_rep_settings s
            where s.studio_id = p_studio and s.user_id = p_rep and s.key = 'day.rep')
    where app.sales_rep_numbers_allowed(p_studio, p_rep)
$$;
revoke all on function app.sales_rep_day(uuid, uuid) from public;
grant execute on function app.sales_rep_day(uuid, uuid) to xp_app;

-- The rep's outgoing calls on the local dates p_from..p_to (the rep's "day.rep" zone,
-- Asia/Kolkata when none or unknown), each with the status its saved outcome ended in
-- (null when no outcome is saved yet).
create function app.sales_rep_calls(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns table (d date, person_id uuid, answered boolean, talk_s int, outcome text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as (select app.sales_rep_tz(p_studio, p_rep) as tz)
    select (c.started_at at time zone z.tz)::date, c.person_id,
           coalesce(c.result = 'answered', false), c.talk_s, t.data ->> 'to'
    from z
    cross join app.sales_calls c
    left join app.sales_timeline t on t.id = c.timeline_id and t.studio_id = c.studio_id
    where app.sales_rep_numbers_allowed(p_studio, p_rep)
      and c.studio_id = p_studio and c.rep_id = p_rep and c.direction = 'out'
      -- Padded a day each side so the (studio, rep, started_at) index serves any zone.
      and c.started_at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
      and c.started_at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
      and (c.started_at at time zone z.tz)::date between p_from and p_to
$$;
revoke all on function app.sales_rep_calls(uuid, uuid, date, date) from public;
grant execute on function app.sales_rep_calls(uuid, uuid, date, date) to xp_app;

-- The rep's results on the same dates. Meetings booked: leads the rep moved to MS. The rest
-- count leads the rep booked (sdr_id) or owns: discovery calls done (reached DC), companies
-- onboarded (CO) and no-shows (NS).
create function app.sales_rep_results(p_studio uuid, p_rep uuid, p_from date, p_to date)
returns table (meetings_booked bigint, discovery_done bigint, onboarded bigint, no_shows bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    with z as (select app.sales_rep_tz(p_studio, p_rep) as tz),
    moves as (
        select t.person_id, p.company_id, t.kind, t.actor_id,
               case when t.kind in ('status', 'call')
                         and (t.data ->> 'from') is distinct from (t.data ->> 'to')
                    then t.data ->> 'to' end as reached,
               (p.sdr_id = p_rep or p.owner_id = p_rep) as theirs
        from z
        cross join app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        where app.sales_rep_numbers_allowed(p_studio, p_rep)
          and t.studio_id = p_studio and t.kind in ('status', 'call', 'onboarded')
          and (t.actor_id = p_rep or p.sdr_id = p_rep or p.owner_id = p_rep)
          and t.at >= (p_from::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  (p_to::timestamp + interval '2 days') at time zone 'UTC'
          and (t.at at time zone z.tz)::date between p_from and p_to
    )
    select count(distinct person_id) filter (where reached = 'MS' and actor_id = p_rep),
           count(distinct person_id) filter (where reached = 'DC' and theirs),
           count(distinct coalesce(company_id, person_id))
               filter (where (reached = 'CO' or kind = 'onboarded') and theirs),
           count(distinct person_id) filter (where reached = 'NS' and theirs)
    from moves
$$;
revoke all on function app.sales_rep_results(uuid, uuid, date, date) from public;
grant execute on function app.sales_rep_results(uuid, uuid, date, date) to xp_app;

-- The rep's next actions due on p_today and overdue before it (open leads they own).
create function app.sales_rep_due(p_studio uuid, p_rep uuid, p_today date)
returns table (due_today bigint, overdue bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*) filter (where p.follow_up_on = p_today),
           count(*) filter (where p.follow_up_on < p_today)
    from app.sales_people p
    where app.sales_rep_numbers_allowed(p_studio, p_rep)
      and p.studio_id = p_studio and p.owner_id = p_rep
      and p.lane <> 'closed' and p.parked_at is null and p.follow_up_on <= p_today
$$;
revoke all on function app.sales_rep_due(uuid, uuid, date) from public;
grant execute on function app.sales_rep_due(uuid, uuid, date) to xp_app;
