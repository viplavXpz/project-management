-- Sales CRM, lane H (the sales lead's views): indexes for the board and the numbers, the
-- numbers aggregate, and the portal-side half of onboarding.
--
-- A rep's row-level security hides colleagues' rows, so the team numbers and the onboarding
-- (which writes projects and notices a sales-only person has no studio right to) go through
-- narrow security-definer functions that check the caller's sales capabilities inside.

------------------------------------------------------------------------------------------
-- Indexes
------------------------------------------------------------------------------------------
-- A month of outgoing calls across the team (the numbers page, no rep named).
create index sales_calls_out_started_idx on app.sales_calls (studio_id, started_at)
    where direction = 'out';
-- Status changes and onboardings in a range (meetings, discovery calls, reasons).
create index sales_timeline_lead_idx on app.sales_timeline (studio_id, at)
    where kind in ('status', 'onboarded');
-- The fresh pool the board counts: unassigned, working, still unknown or in follow-up.
create index sales_people_fresh_idx on app.sales_people (studio_id)
    where owner_id is null and lane = 'working' and status in ('UNKNOWN', 'FU');
-- Parked leads waiting for review.
create index sales_people_parked_idx on app.sales_people (studio_id)
    where parked_at is not null;

------------------------------------------------------------------------------------------
-- Numbers
------------------------------------------------------------------------------------------
-- The aggregate itself, no access check (only the wrapper below calls it; not granted).
-- Days are the rep's own: a call is counted on the local date in the rep's "day.rep" zone
-- (Asia/Kolkata when none or unknown). The range is padded by a day on each side so the
-- (studio, started_at) indexes serve it whatever the zones.
--   $1 studio · $2 from (local date) · $3 to (local date, inclusive)
--   $4 by: rep | list | segment | country | week · $5 rep (null: everyone)
create function app.sales_numbers_core(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid)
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
    ),
    call_keyed as (
        select c.*,
               case $4::text
                   when 'rep' then coalesce(c.rep_id::text, '')
                   when 'list' then coalesce(p.list_id::text, '')
                   when 'segment' then coalesce(co.segment, '')
                   when 'country' then coalesce(p.country::text, co.country::text, '')
                   else date_trunc('week', c.d::timestamp)::date::text
               end as k
        from calls c
        left join app.sales_people p on p.id = c.person_id
        left join app.sales_companies co on co.id = p.company_id
        where c.d between $2::date and $3::date
    ),
    call_agg as (
        select k,
               count(*) as dials,
               count(distinct (rep_id, d, person_id)) filter (where person_id is not null) as people_called,
               count(*) filter (where result = 'answered') as pickups,
               coalesce(sum(talk_s), 0)::bigint as talk_s
        from call_keyed group by k
    ),
    tl as (
        select t.kind, t.data, t.person_id, p.company_id, p.list_id, p.country as pcountry,
               co.segment, co.country as ccountry,
               coalesce(t.actor_id, p.owner_id) as rep_id,
               (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date as d
        from app.sales_timeline t
        join app.sales_people p on p.id = t.person_id
        left join app.sales_companies co on co.id = p.company_id
        left join zones z on z.rep_id = coalesce(t.actor_id, p.owner_id)
        where t.studio_id = $1 and t.kind in ('status', 'onboarded')
          and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
          and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
          and ($5::uuid is null or coalesce(t.actor_id, p.owner_id) = $5::uuid)
    ),
    tl_keyed as (
        select tl.*,
               case $4::text
                   when 'rep' then coalesce(tl.rep_id::text, '')
                   when 'list' then coalesce(tl.list_id::text, '')
                   when 'segment' then coalesce(tl.segment, '')
                   when 'country' then coalesce(tl.pcountry::text, tl.ccountry::text, '')
                   else date_trunc('week', tl.d::timestamp)::date::text
               end as k
        from tl
        where tl.d between $2::date and $3::date
    ),
    tl_agg as (
        select k,
               count(*) filter (where kind = 'status' and data ->> 'to' = 'MS') as meetings,
               count(*) filter (where kind = 'status' and data ->> 'to' = 'DC') as discovery_done,
               count(distinct coalesce(company_id, person_id)) filter (where kind = 'onboarded') as onboarded,
               count(*) filter (where kind = 'status' and coalesce(data ->> 'lost_reason', '') <> '') as not_going_ahead
        from tl_keyed group by k
    ),
    joined as (
        select coalesce(a.k, b.k) as k,
               coalesce(a.dials, 0) as dials, coalesce(a.people_called, 0) as people_called,
               coalesce(a.pickups, 0) as pickups, coalesce(a.talk_s, 0) as talk_s,
               coalesce(b.meetings, 0) as meetings, coalesce(b.discovery_done, 0) as discovery_done,
               coalesce(b.onboarded, 0) as onboarded, coalesce(b.not_going_ahead, 0) as not_going_ahead
        from call_agg a full join tl_agg b on a.k = b.k
    )
    select j.k,
           case $4::text
               when 'rep' then coalesce((select u.display_name from app.users u where u.id = nullif(j.k, '')::uuid), 'Nobody')
               when 'list' then coalesce((select l.name from app.sales_lists l where l.id = nullif(j.k, '')::uuid), 'No list')
               else case when j.k = '' then 'Unknown' else j.k end
           end as label,
           j.dials, j.people_called, j.pickups, j.talk_s,
           j.meetings, j.discovery_done, j.onboarded, j.not_going_ahead,
           case when $4::text = 'list' and j.k <> ''
                then (select count(*) from app.sales_people q
                      where q.studio_id = $1 and q.list_id = j.k::uuid)
           end as people
    from joined j
    order by case when $4::text = 'week' then j.k end, 2, j.k
$$;
revoke all on function app.sales_numbers_core(uuid, date, date, text, uuid) from public;

-- Reasons for "not going ahead" in the range, most common first.
create function app.sales_numbers_reasons_core(p_studio uuid, p_from date, p_to date, p_rep uuid)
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
    where t.studio_id = $1 and t.kind = 'status'
      and coalesce(t.data ->> 'lost_reason', '') <> ''
      and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
      and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
      and (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date between $2::date and $3::date
      and ($4::uuid is null or coalesce(t.actor_id, p.owner_id) = $4::uuid)
    group by 1
    order by 2 desc, 1
$$;
revoke all on function app.sales_numbers_reasons_core(uuid, date, date, uuid) from public;

-- The caller's numbers. A holder of sales.numbers (or sales.see_all) may cut them any way and
-- name any rep; any other sales user gets their own numbers by week whatever they ask for.
create function app.sales_numbers(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid)
returns table (
    k text, label text, dials bigint, people_called bigint, pickups bigint, talk_s bigint,
    meetings bigint, discovery_done bigint, onboarded bigint, not_going_ahead bigint, people bigint
)
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_by text := p_by;
    v_rep uuid := p_rep;
begin
    if p_studio is distinct from app.sales_studio_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if p_by not in ('rep', 'list', 'segment', 'country', 'week') then
        raise exception 'bad cut' using errcode = '22023';
    end if;
    if not (app.sales_has_cap('sales.numbers') or app.sales_sees_all()) then
        if app.current_user_id() is null or not app.sales_has_cap('sales.use') then
            raise exception 'sales_not_found' using errcode = '42501';
        end if;
        v_by := 'week';
        v_rep := app.current_user_id();
    end if;
    return query select * from app.sales_numbers_core(p_studio, p_from, p_to, v_by, v_rep);
end
$$;
revoke all on function app.sales_numbers(uuid, date, date, text, uuid) from public;
grant execute on function app.sales_numbers(uuid, date, date, text, uuid) to xp_app;

create function app.sales_numbers_reasons(p_studio uuid, p_from date, p_to date, p_rep uuid)
returns table (reason text, n bigint)
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_rep uuid := p_rep;
begin
    if p_studio is distinct from app.sales_studio_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if not (app.sales_has_cap('sales.numbers') or app.sales_sees_all()) then
        if app.current_user_id() is null or not app.sales_has_cap('sales.use') then
            raise exception 'sales_not_found' using errcode = '42501';
        end if;
        v_rep := app.current_user_id();
    end if;
    return query select * from app.sales_numbers_reasons_core(p_studio, p_from, p_to, v_rep);
end
$$;
revoke all on function app.sales_numbers_reasons(uuid, date, date, uuid) from public;
grant execute on function app.sales_numbers_reasons(uuid, date, date, uuid) to xp_app;

------------------------------------------------------------------------------------------
-- Onboarding: the portal side
------------------------------------------------------------------------------------------
-- Makes the draft project of an onboarded sales company, the studio note naming the client
-- contacts, and an in-app notice for everyone who may create projects (but the actor).
-- The portal's own project insert needs a studio role that reaches every project, which a
-- sales-only person does not hold; this does the same insert after checking that the caller
-- may onboard the sales company (its owner, or the sales lead). Answers false when the code is
-- taken (the caller tries the next number, as projects::insert_with_code does).
create function app.sales_onboard_project(
    p_sales_company uuid, p_client_company uuid, p_project uuid, p_code text, p_name text,
    p_note text, p_notice_title text, p_now timestamptz
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_user uuid := app.current_user_id();
    v_rows int;
begin
    if v_studio is null or v_user is null or not app.sales_has_cap('sales.use') then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if not exists (
        select 1 from app.sales_companies c
        where c.id = p_sales_company and c.studio_id = v_studio
          and (app.sales_sees_all() or c.owner_id = v_user)
    ) then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if not exists (select 1 from app.client_companies cc
                   where cc.id = p_client_company and cc.studio_id = v_studio) then
        raise exception 'sales_not_found' using errcode = '23503';
    end if;
    insert into app.projects (id, studio_id, client_company_id, code, name, round_limit,
                              feedback_send_mode, created_at, updated_at)
    values (p_project, v_studio, p_client_company, p_code, p_name, 3, 'any_member', p_now, p_now)
    on conflict do nothing;
    get diagnostics v_rows = row_count;
    if v_rows = 0 then
        return false;
    end if;
    if btrim(p_note) <> '' then
        insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at, send_to_client)
        values (v_studio, p_project, p_note, v_user, p_now, false);
    end if;
    insert into app.notifications (studio_id, user_id, event, category, project_id, title, body,
                                   target, created_at)
    select v_studio, u.id, 'sales_onboarded', 'my_work', p_project, p_notice_title, '',
           '/projects/' || p_project::text, p_now
    from app.users u
    join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
    where u.studio_id = v_studio and u.status = 'active' and u.side = 'studio'
      and u.id <> v_user
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = m.role_id and rc.studio_id = m.studio_id
                    and rc.cap_key = 'project.create')
      and (not m.is_freelancer or m.access_ends_on >= (p_now at time zone 'Asia/Kolkata')::date);
    return true;
end
$$;
revoke all on function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz) from public;
grant execute on function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz) to xp_app;
