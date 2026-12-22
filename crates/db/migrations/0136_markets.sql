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
-- India fallback ('default': a first main number may still settle it) or a person ('hand').
alter table app.sales_people
    add column market_from text not null default 'move'
        check (market_from in ('move', 'list', 'country', 'phone', 'default', 'hand'));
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
    new.market_from := 'default';
    return new;
end
$$;
create trigger sales_people_market
    before insert on app.sales_people
    for each row execute function app.sales_people_market();

-- A lead that arrived with no list and no country takes its market from its first main number.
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
           and p.market_from = 'default';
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
revoke all on function app.sales_phones_market() from public;
revoke all on function app.sales_market_empty_notice(text, text, text, date, timestamptz) from public;
grant execute on function app.sales_market_empty_notice(text, text, text, date, timestamptz) to xp_app;
grant execute on function app.sales_people_market() to xp_app;
grant execute on function app.sales_phones_market() to xp_app;

------------------------------------------------------------------------------------------
-- 5. Unknown callers: a +91 number is India's, any other International's, so the right side
--    sees them (the market comes from the number on arrival, as for any lead without a list)
------------------------------------------------------------------------------------------
-- Does the context user take leads of this market: the sales manager, an Admin or the system
-- context take every market, an SDR their own, an SDR with no market yet any.
create function app.sales_takes_market(p_market text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_sees_all()
        or coalesce((select m.market = p_market from app.sales_rep_markets m
                     where m.user_id = app.current_user_id()), true)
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
