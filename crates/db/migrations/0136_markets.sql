-- Markets: Indian and international sales kept apart (owner's plan of 22 Dec 2026).
--
-- 1. A market (india, international) on every list, lead, SDR and template:
--    - lists: chosen when the list is made; existing lists become India;
--    - leads: set when the lead arrives, from its list, else its country, else its phone code,
--      else India (the trigger below, so every way a lead arrives follows the rule, the release
--      before included); it stays with the lead when the lead moves to another list; existing
--      leads become India;
--    - SDRs: app.sales_rep_markets, one market each for now; every SDR (not the sales manager,
--      not an Admin) becomes India; an SDR with no market gets no hand-out;
--    - templates (email and WhatsApp): india, international or both; existing ones are both.
-- 2. One closer per market: the closer setting keeps `user_id` (India, as the release before
--    reads it) and gains `international_id`, the same person to start.
-- 3. Browser calling abroad has a switch (calling.abroad); a studio that already calls other
--    countries from the browser keeps doing so.
-- 4. The sales manager's notice when a market runs out of fresh leads.
--
-- Expand-only: the release before writes no market. Its new lists read India (the column
-- default) and its new leads get theirs from the trigger.

------------------------------------------------------------------------------------------
-- 1. Markets
------------------------------------------------------------------------------------------
alter table app.sales_lists
    add column market text not null default 'india'
        check (market in ('india', 'international'));

-- Every lead now is India (the column default fills the rows already there), then new rows get
-- theirs from the trigger.
alter table app.sales_people
    add column market text not null default 'india'
        check (market in ('india', 'international'));
alter table app.sales_people alter column market drop default;
-- Where the market came from: the data move ('move'), the list, the country, the number, the
-- India fallback ('default') or a person ('hand'). 'arriving': the India fallback while the
-- lead's own transaction is still open, when a first valid main number may still settle it
-- ('phone'); at commit it becomes 'default', and a number added later never moves the lead.
alter table app.sales_people
    add column market_from text not null default 'move'
        check (market_from in ('move', 'list', 'country', 'phone', 'arriving', 'default', 'hand'));
alter table app.sales_people alter column market_from set default 'default';
create index sales_people_market_idx on app.sales_people (studio_id, market);

-- A lead's market on arrival. Definer: the list and the company are read whoever inserts the
-- lead (a rep's view of a company may not show its country).
create function app.sales_people_market() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_market text;
    v_country text;
begin
    if new.market is not null then
        new.market_from := coalesce(nullif(new.market_from, 'default'), 'hand');
        return new;
    end if;
    if new.list_id is not null then
        select l.market into v_market
        from app.sales_lists l
        where l.id = new.list_id and l.studio_id = new.studio_id;
        if v_market is not null then
            new.market := v_market;
            new.market_from := 'list';
            return new;
        end if;
    end if;
    v_country := nullif(btrim(new.country), '');
    if v_country is null and new.company_id is not null then
        select nullif(btrim(c.country), '') into v_country
        from app.companies c
        where c.id = new.company_id and c.studio_id = new.studio_id;
    end if;
    if v_country is not null then
        new.market := case when upper(v_country) = 'IN' then 'india' else 'international' end;
        new.market_from := 'country';
        return new;
    end if;
    new.market := 'india';
    new.market_from := 'arriving';
    return new;
end
$$;
create trigger sales_people_market
    before insert on app.sales_people
    for each row execute function app.sales_people_market();

-- The arrival is over at commit: an India fallback no number settled stays India ('default').
create function app.sales_people_market_settle() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    update app.sales_people set market_from = 'default'
     where id = new.id and market_from = 'arriving';
    return null;
end
$$;
create constraint trigger sales_people_market_settle
    after insert on app.sales_people
    deferrable initially deferred
    for each row when (new.market_from = 'arriving')
    execute function app.sales_people_market_settle();

-- A lead that arrived with no list and no country takes its market from its first valid main
-- number, added as it arrives (the same transaction). A number added later moves nothing.
create function app.sales_phones_market() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.is_main and new.valid then
        update app.sales_people p
           set market = case when new.e164 like '+91%' then 'india' else 'international' end,
               market_from = 'phone'
         where p.id = new.person_id and p.studio_id = new.studio_id
           and p.market_from = 'arriving';
    end if;
    return new;
end
$$;
create trigger sales_phones_market
    after insert on app.sales_phones
    for each row execute function app.sales_phones_market();

-- SDRs' markets. Read by every sales user of the studio (the pickers group by market) and the
-- system context; written by whoever holds sales.settings.
create table app.sales_rep_markets (
    user_id    uuid primary key,
    studio_id  uuid not null references app.studios (id),
    market     text not null check (market in ('india', 'international')),
    updated_at timestamptz not null default now(),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_rep_markets_studio_idx on app.sales_rep_markets (studio_id, market);

alter table app.sales_rep_markets enable row level security;
alter table app.sales_rep_markets force row level security;
create policy owner_all on app.sales_rep_markets as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_select on app.sales_rep_markets as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_rep_markets as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.sales_has_cap('sales.settings')))
    with check (studio_id = (select app.current_studio_id())
                and (select app.sales_has_cap('sales.settings')));
grant select, insert, update, delete on app.sales_rep_markets to xp_app;

-- Every SDR becomes India: a sales grant that may use sales but does not see everyone's (the
-- sales manager and Admins get no hand-out unless they are given a market and a target).
insert into app.sales_rep_markets (user_id, studio_id, market)
select g.user_id, g.studio_id, 'india'
from app.sales_grants g
join app.users u on u.id = g.user_id and u.studio_id = g.studio_id
where exists (select 1 from app.role_capabilities rc
              where rc.role_id = g.role_id and rc.cap_key = 'sales.use')
  and not exists (select 1 from app.role_capabilities rc
                  where rc.role_id = g.role_id and rc.cap_key = 'sales.see_all')
on conflict (user_id) do nothing;

-- Templates: India, International or both (every existing one is for both).
alter table app.sales_email_templates
    add column market text not null default 'both'
        check (market in ('india', 'international', 'both'));
alter table app.sales_wa_templates
    add column market text not null default 'both'
        check (market in ('india', 'international', 'both'));

------------------------------------------------------------------------------------------
-- 2. One closer per market (the same person to start)
------------------------------------------------------------------------------------------
update app.sales_settings
   set value = value || jsonb_build_object('international_id', value -> 'user_id')
 where key = 'lead.closer' and jsonb_typeof(value) = 'object'
   and not value ? 'international_id';

------------------------------------------------------------------------------------------
-- 3. Browser calling abroad: on where the studio already calls another country from the browser
------------------------------------------------------------------------------------------
insert into app.sales_settings (studio_id, key, value)
select s.studio_id, 'calling.abroad', 'true'::jsonb
from app.sales_settings s
where s.key = 'calling.countries' and jsonb_typeof(s.value) = 'array'
  and exists (select 1 from jsonb_array_elements_text(s.value) c
              where btrim(c) not in ('+91', '91'))
on conflict do nothing;

------------------------------------------------------------------------------------------
-- 4. "No fresh International leads left": a notice to the sales manager, once a day a market
------------------------------------------------------------------------------------------
-- In the system context only (the hand-out job). Returns how many were told. Definer: the
-- system context cannot write anyone's notices.
create function app.sales_market_empty_notice(
    p_market text, p_title text, p_body text, p_day date, p_now timestamptz
) returns int
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_key text := 'sales_market_empty:' || p_market || ':' || p_day::text;
    v_rows int;
begin
    if v_studio is null or app.current_user_id() is not null
       or p_market not in ('india', 'international') then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    insert into app.notifications (studio_id, user_id, event, category, title, body, target,
                                   batch_key, created_at)
    select v_studio, u.id, 'sales_market_empty', 'my_work', p_title, coalesce(p_body, ''),
           '/sales/imports', v_key, p_now
    from app.sales_grants g
    join app.users u on u.id = g.user_id and u.studio_id = g.studio_id
    where g.studio_id = v_studio and u.status = 'active'
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = g.role_id and rc.cap_key = 'sales.see_all')
      and not exists (select 1 from app.notifications n
                      where n.user_id = u.id and n.batch_key = v_key);
    get diagnostics v_rows = row_count;
    return v_rows;
end
$$;

revoke all on function app.sales_people_market() from public;
revoke all on function app.sales_people_market_settle() from public;
revoke all on function app.sales_phones_market() from public;
revoke all on function app.sales_market_empty_notice(text, text, text, date, timestamptz) from public;
grant execute on function app.sales_market_empty_notice(text, text, text, date, timestamptz) to xp_app;
grant execute on function app.sales_people_market() to xp_app;
grant execute on function app.sales_people_market_settle() to xp_app;
grant execute on function app.sales_phones_market() to xp_app;

------------------------------------------------------------------------------------------
-- 5. Unknown callers: a +91 number is India's, any other International's, so the right side
--    sees them (the market comes from the number on arrival, as for any lead without a list)
------------------------------------------------------------------------------------------
-- Does the context user take leads of this market: the sales manager, an Admin or the system
-- context take every market, an SDR their own; an SDR with no market takes none.
create function app.sales_takes_market(p_market text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_sees_all()
        or coalesce((select m.market = p_market from app.sales_rep_markets m
                     where m.user_id = app.current_user_id()), false)
$$;

create or replace function app.sales_inbox_rows(
    p_filter text, p_channel text, p_after timestamptz, p_after_id uuid, p_limit int)
returns table (
    person_id uuid, name text, company_name text, owner_id uuid,
    needs_whatsapp_at timestamptz, needs_email_at timestamptz, needs_call_at timestamptz,
    needs_whatsapp_last_at timestamptz, needs_email_last_at timestamptz, needs_call_last_at timestamptz,
    needs_preview text, waiting_since timestamptz,
    do_not_contact boolean, whatsapp_opt_out boolean,
    main_phone_id uuid, main_phone text, main_phone_valid boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id, p.name, c.name, p.owner_id,
           p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at,
           p.needs_whatsapp_last_at, p.needs_email_last_at, p.needs_call_last_at,
           p.needs_preview, w.since,
           p.do_not_contact, p.whatsapp_opt_out, ph.id, ph.e164, ph.valid
    from app.sales_people p
    left join app.companies c on c.id = p.company_id
    left join app.sales_phones ph on ph.person_id = p.id and ph.is_main
    cross join lateral (
        select case p_channel
                   when 'whatsapp' then p.needs_whatsapp_at
                   when 'email' then p.needs_email_at
                   when 'call' then p.needs_call_at
                   else least(p.needs_whatsapp_at, p.needs_email_at, p.needs_call_at)
               end as since) w
    where p.studio_id = app.sales_studio_id()
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and w.since is not null
      and app.sales_inbox_visible(p_filter, p.owner_id, p.unknown_caller)
      and (p.owner_id is not null or app.sales_takes_market(p.market))
      and (p_after is null or (w.since, p.id) > (p_after, p_after_id))
    order by w.since, p.id
    limit least(greatest(coalesce(p_limit, 50), 1), 100)
$$;

create or replace function app.sales_inbox_count(p_filter text) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*)::integer
    from app.sales_people p
    where p.studio_id = (select app.sales_studio_id())
      and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null)
      and (select app.sales_has_cap('sales.use'))
      and coalesce(
          case p_filter
              when 'mine' then p.owner_id = (select app.current_user_id())
              when 'unassigned' then p.owner_id is null
                                     and (p.unknown_caller or (select app.sales_sees_all()))
              when 'all' then (select app.sales_sees_all())
              else p.owner_id = (select app.current_user_id())
                   or (p.owner_id is null and (p.unknown_caller or (select app.sales_sees_all())))
          end, false)
      and (p.owner_id is not null or (select app.sales_sees_all()) or app.sales_takes_market(p.market))
$$;

create or replace function app.sales_inbox_claimable(p_person uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use') and exists (
        select 1 from app.sales_people p
        where p.id = p_person and p.studio_id = app.sales_studio_id() and p.owner_id is null
          and (p.unknown_caller or app.sales_sees_all())
          and app.sales_takes_market(p.market)
          and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null))
$$;

create or replace function app.sales_inbox_claim(p_person uuid, p_now timestamptz) returns jsonb
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_me      uuid := app.current_user_id();
    v_studio  uuid := app.sales_studio_id();
    v_company uuid;
    v_owner   uuid;
    v_flagged boolean;
    v_unknown boolean;
    v_moved   uuid[];
begin
    if v_me is null or not app.sales_has_cap('sales.use') then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    select p.company_id into v_company
    from app.sales_people p where p.id = p_person and p.studio_id = v_studio;
    if not found then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    select p.owner_id,
           (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null),
           p.unknown_caller
    into v_owner, v_flagged, v_unknown
    from app.sales_people p where p.id = p_person and p.studio_id = v_studio for update;
    if not found then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    if v_owner = v_me then
        return jsonb_build_object('result', 'mine', 'moved', '[]'::jsonb);
    end if;
    -- A person nobody has flagged is not an Inbox row: nothing to claim, nothing to learn.
    if not v_flagged then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    if v_owner is not null then
        return jsonb_build_object('result', 'already_claimed', 'moved', '[]'::jsonb);
    end if;
    -- An unassigned person who is not an unknown caller is the sales lead's (design §5).
    if not v_unknown and not app.sales_sees_all() then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    -- An unknown caller of the other market is the other side's (22 Dec 2026).
    if not app.sales_takes_market((select p.market from app.sales_people p where p.id = p_person)) then
        return jsonb_build_object('result', 'not_found', 'moved', '[]'::jsonb);
    end if;
    update app.sales_people set owner_id = v_me, updated_at = p_now where id = p_person;
    v_moved := array[p_person];
    return jsonb_build_object('result', 'claimed', 'moved', to_jsonb(v_moved));
end
$$;

revoke all on function app.sales_takes_market(text) from public;
grant execute on function app.sales_takes_market(text) to xp_app;

------------------------------------------------------------------------------------------
-- 6. An SDR who becomes the sales manager (a sales role that sees everyone's), or leaves the
--    sales roles, loses their market: no hand-out until given one again (decision 18).
------------------------------------------------------------------------------------------
-- Definer: the person changing roles (an Admin) may not hold sales.settings.
create function app.sales_grants_market() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if tg_op = 'DELETE' then
        delete from app.sales_rep_markets where user_id = old.user_id;
        return old;
    end if;
    if exists (select 1 from app.role_capabilities rc
               where rc.role_id = new.role_id and rc.cap_key = 'sales.see_all') then
        delete from app.sales_rep_markets where user_id = new.user_id;
    end if;
    return new;
end
$$;
create trigger sales_grants_market
    after insert or update of role_id or delete on app.sales_grants
    for each row execute function app.sales_grants_market();
revoke all on function app.sales_grants_market() from public;
grant execute on function app.sales_grants_market() to xp_app;

------------------------------------------------------------------------------------------
-- 7. Lead preferences saved before markets narrow only within the SDR's market (decision 17):
--    countries of the other market go (every SDR is India now, so every country but IN), and
--    lists of the other market.
------------------------------------------------------------------------------------------
--    A limit that would be left empty (an SDR set to "UAE only") is left as it is, never widened
--    to "any": the Team page lists those SDRs for the sales manager to decide.
with narrowed as (
    select s.user_id, s.value,
           (select jsonb_agg(c.v order by c.n)
            from jsonb_array_elements_text(
                     case when jsonb_typeof(s.value -> 'countries') = 'array'
                          then s.value -> 'countries' else '[]'::jsonb end)
                 with ordinality c(v, n)
            where (upper(btrim(c.v)) = 'IN') = (m.market = 'india')) as countries,
           (select jsonb_agg(l.v order by l.n)
            from jsonb_array_elements_text(
                     case when jsonb_typeof(s.value -> 'list_ids') = 'array'
                          then s.value -> 'list_ids' else '[]'::jsonb end)
                 with ordinality l(v, n)
            where not exists (select 1 from app.sales_lists sl
                              where sl.id::text = l.v and sl.market <> m.market)) as list_ids
    from app.sales_rep_settings s
    join app.sales_rep_markets m on m.user_id = s.user_id
    where s.key = 'day.takes' and jsonb_typeof(s.value) = 'object'
)
update app.sales_rep_settings s
   set value = s.value
       || case when n.countries is not null then jsonb_build_object('countries', n.countries)
               else '{}'::jsonb end
       || case when n.list_ids is not null then jsonb_build_object('list_ids', n.list_ids)
               else '{}'::jsonb end
  from narrowed n
 where s.user_id = n.user_id and s.key = 'day.takes';

------------------------------------------------------------------------------------------
-- 8. The numbers of one market: calls and outcomes of that market's leads (whoever made them,
--    and whatever market the SDR works now), and any cut split by the leads' market in one pass
--    ('week:market', 'rep:market'...). The release before asks the five-argument ones.
------------------------------------------------------------------------------------------
create function app.sales_numbers_core(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid,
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

create function app.sales_numbers_reasons_core(p_studio uuid, p_from date, p_to date, p_rep uuid,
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
      and t.at >= ($2::date::timestamp - interval '1 day') at time zone 'UTC'
      and t.at <  ($3::date::timestamp + interval '2 days') at time zone 'UTC'
      and (t.at at time zone coalesce(z.tz, 'Asia/Kolkata'))::date between $2::date and $3::date
      and ($4::uuid is null or coalesce(t.actor_id, p.owner_id) = $4::uuid)
      and ($5::text is null or p.market = $5::text)
    group by 1
    order by 2 desc, 1
$$;

create function app.sales_numbers(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid,
                                  p_market text)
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
    v_market text := p_market;
begin
    if p_studio is distinct from app.sales_studio_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    -- A cut with ':market' ('week:market'...) is split by the leads' market: keyed "key|market".
    if split_part(p_by, ':', 1) not in ('rep', 'list', 'segment', 'country', 'week')
       or (p_by like '%:%' and p_by not like '%:market') then
        raise exception 'bad cut' using errcode = '22023';
    end if;
    if p_market is not null and p_market not in ('india', 'international') then
        raise exception 'bad market' using errcode = '22023';
    end if;
    if not (app.sales_has_cap('sales.numbers') or app.sales_sees_all()) then
        if app.current_user_id() is null or not app.sales_has_cap('sales.use') then
            raise exception 'sales_not_found' using errcode = '42501';
        end if;
        v_by := 'week';
        v_rep := app.current_user_id();
        v_market := null;
    end if;
    return query select * from app.sales_numbers_core(p_studio, p_from, p_to, v_by, v_rep, v_market);
end
$$;

create function app.sales_numbers_reasons(p_studio uuid, p_from date, p_to date, p_rep uuid,
                                          p_market text)
returns table (reason text, n bigint)
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v_rep uuid := p_rep;
    v_market text := p_market;
begin
    if p_studio is distinct from app.sales_studio_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    if p_market is not null and p_market not in ('india', 'international') then
        raise exception 'bad market' using errcode = '22023';
    end if;
    if not (app.sales_has_cap('sales.numbers') or app.sales_sees_all()) then
        if app.current_user_id() is null or not app.sales_has_cap('sales.use') then
            raise exception 'sales_not_found' using errcode = '42501';
        end if;
        v_rep := app.current_user_id();
        v_market := null;
    end if;
    return query select * from app.sales_numbers_reasons_core(p_studio, p_from, p_to, v_rep, v_market);
end
$$;

revoke all on function app.sales_numbers_core(uuid, date, date, text, uuid, text) from public;
revoke all on function app.sales_numbers_reasons_core(uuid, date, date, uuid, text) from public;
revoke all on function app.sales_numbers(uuid, date, date, text, uuid, text) from public;
grant execute on function app.sales_numbers(uuid, date, date, text, uuid, text) to xp_app;
revoke all on function app.sales_numbers_reasons(uuid, date, date, uuid, text) from public;
grant execute on function app.sales_numbers_reasons(uuid, date, date, uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 9. An SDR moved to the other market mid-day: the fresh leads of their old market handed out
--    today and given back no longer count against today's hand-out, so the top-up fills their
--    day from the new market. Definer: the day's hand-out rows are the system context's to
--    write; this one change is the sales manager's (sales.settings).
------------------------------------------------------------------------------------------
create function app.sales_topup_given_back(p_rep uuid, p_day date, p_n int) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null or not app.sales_has_cap('sales.settings') then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    update app.sales_topups
       set given = greatest(given - greatest(coalesce(p_n, 0), 0), 0)
     where rep_id = p_rep and day = p_day and studio_id = app.sales_studio_id();
end
$$;
revoke all on function app.sales_topup_given_back(uuid, date, int) from public;
grant execute on function app.sales_topup_given_back(uuid, date, int) to xp_app;
