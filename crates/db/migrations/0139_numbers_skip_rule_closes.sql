-- A lead the no-mobile rule closed (its history entry carries `data.rule`) is the tool's
-- doing, not a lead saying no: Numbers no longer count it as "not going ahead", nor its reason
-- (the owner, 23 Dec; review round 2). Both cores are as 0136 wrote them, with only the
-- `not (t.data ? 'rule')` line added. Expand-only: `create or replace`, same signatures, so the
-- release before keeps working and the grants stay.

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
          and (t.kind in ('status', 'onboarded')
               or (t.kind = 'call' and (t.data ->> 'to') in ('MS', 'DC')
                   and (t.data ->> 'from') is distinct from (t.data ->> 'to'))
               or (t.kind = 'call' and coalesce(t.data ->> 'lost_reason', '') <> ''))
          and not (t.data ? 'rule')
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
      and (t.kind = 'status'
           or (t.kind = 'call' and coalesce(t.data ->> 'lost_reason', '') <> ''))
      and coalesce(t.data ->> 'lost_reason', '') <> ''
      and not (t.data ? 'rule')
      and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
      and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
      and (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date between $2::date and $3::date
      and ($4::uuid is null or coalesce(t.actor_id, p.owner_id) = $4::uuid)
      and ($5::text is null or p.market = $5::text)
    group by 1
    order by 2 desc, 1
$$;
