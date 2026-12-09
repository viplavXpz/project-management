-- Wave 2 review fixes (the server packet R). One section per finding; each says what it fixes.

------------------------------------------------------------------------------------------
-- S3: only unknown callers are every rep's to see and claim in the Inbox
------------------------------------------------------------------------------------------
-- Design §5: unassigned people are the sales lead's and Admin's; §8.6: the unassigned Inbox
-- rows a rep sees and may claim are unknown callers. Until now every unassigned person with
-- something waiting (an imported pool lead who replied, a copied Twenty flag) showed in every
-- rep's Inbox and could be claimed. A person made as an unknown caller is now marked so, and
-- every reader of the Inbox (rows, count, the visibility test, claimable, claim) keeps other
-- unassigned people for those who see all.
alter table app.sales_people add column unknown_caller boolean not null default false;
-- The unknown callers made so far (by calling_db::inbound::unknown_caller, never copied).
update app.sales_people set unknown_caller = true
where owner_id is null and twenty_id is null and data_source = 'Incoming call'
  and status = 'UNKNOWN' and name like 'Unknown caller +%';

-- May the context user see an Inbox row of this owner under `p_filter`?
-- usual = mine + unassigned; mine; unassigned; all (needs sales.see_all). An unassigned row is
-- a rep's to see only when it is an unknown caller; the sales lead and Admin see every one.
create function app.sales_inbox_visible(p_filter text, p_owner uuid, p_unknown_caller boolean)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use') and coalesce(
        case p_filter
            when 'mine' then p_owner = app.current_user_id()
            when 'unassigned' then p_owner is null and (p_unknown_caller or app.sales_sees_all())
            when 'all' then app.sales_sees_all()
            else p_owner = app.current_user_id()
                 or (p_owner is null and (p_unknown_caller or app.sales_sees_all()))
        end, false)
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
    left join app.sales_companies c on c.id = p.company_id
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
      and (p_after is null or (w.since, p.id) > (p_after, p_after_id))
    order by w.since, p.id
    limit least(greatest(coalesce(p_limit, 50), 1), 100)
$$;

drop function app.sales_inbox_visible(text, uuid);

-- The count (0064's one-lookup form): the same rules as app.sales_inbox_visible, inlined.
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
$$;

-- Is this an unassigned Inbox row the context user may claim: an unknown caller, or any
-- unassigned row for someone who sees all? Sending or Done on such a row answers "claim first".
create or replace function app.sales_inbox_claimable(p_person uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use') and exists (
        select 1 from app.sales_people p
        where p.id = p_person and p.studio_id = app.sales_studio_id() and p.owner_id is null
          and (p.unknown_caller or app.sales_sees_all())
          and (p.needs_whatsapp_at is not null or p.needs_email_at is not null or p.needs_call_at is not null))
$$;

-- Claim an unassigned Inbox row (and its company, with everyone there). A rep may claim only
-- an unknown caller; any other unassigned person answers not_found, as if it were not there.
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
    -- Always the company first, then the person: two claims in one company cannot deadlock.
    if v_company is not null then
        perform 1 from app.sales_companies c where c.id = v_company for update;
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
    if v_company is not null then
        update app.sales_companies set owner_id = v_me, updated_at = p_now
        where id = v_company and owner_id is null;
        with moved as (
            update app.sales_people set owner_id = v_me, updated_at = p_now
            where company_id = v_company and owner_id is null returning id)
        select coalesce(array_agg(id), '{}') into v_moved from moved;
    else
        update app.sales_people set owner_id = v_me, updated_at = p_now where id = p_person;
        v_moved := array[p_person];
    end if;
    return jsonb_build_object('result', 'claimed', 'moved', to_jsonb(v_moved));
end
$$;

revoke all on function app.sales_inbox_visible(text, uuid, boolean) from public;
grant execute on function app.sales_inbox_visible(text, uuid, boolean) to xp_app;

------------------------------------------------------------------------------------------
-- C1: a covering rep's wrap-up and status change see the person to the end
------------------------------------------------------------------------------------------
-- A covering rep sees a covered person only while the person is due inside the cover
-- (app.sales_cover_person_ids). The wrap-up writes the status first; when the new follow-up or
-- retry falls after the cover, the statements after it (the retry, the timeline entry, the
-- call's wrap-up mark) no longer saw the person: 500, and the call stayed waiting for a
-- wrap-up. Visibility is now decided once, when the person is locked: app.sales_cover_hold
-- notes the person for the rest of the transaction (a transaction-local setting), and the
-- people a rep sees beyond their own include the held ones. A held person must still belong
-- to a rep the caller actively covers, so a forged setting reveals nothing outside a cover.
create function app.sales_cover_held() returns uuid[]
language sql stable
set search_path = app, pg_temp
as $$
    select string_to_array(nullif(current_setting('app.sales_cover_held', true), ''), ',')::uuid[]
$$;
revoke all on function app.sales_cover_held() from public;

-- Hold `p_person` for the rest of the transaction when the context user sees them through a
-- cover now. True when held.
create function app.sales_cover_hold(p_person uuid) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null
       or not exists (select 1 from app.sales_cover_person_ids(app.current_user_id()) c(id)
                      where c.id = p_person) then
        return false;
    end if;
    perform set_config('app.sales_cover_held',
                       concat_ws(',', nullif(current_setting('app.sales_cover_held', true), ''),
                                 p_person::text),
                       true);
    return true;
end
$$;
revoke all on function app.sales_cover_hold(uuid) from public;
grant execute on function app.sales_cover_hold(uuid) to xp_app;

-- Lane B's body (contract C1), plus the people held in this transaction.
create or replace function app.sales_extra_person_ids() returns setof uuid
language sql stable security definer rows 10
set search_path = app, pg_temp
as $$
    select app.sales_cover_person_ids(app.current_user_id())
    where app.current_user_id() is not null
    union
    select p.id
    from app.sales_people p
    join app.sales_cover c on c.studio_id = p.studio_id and c.covered_rep = p.owner_id
    where app.current_user_id() is not null
      and app.sales_cover_held() is not null
      and p.id = any (app.sales_cover_held())
      and c.covering_rep = app.current_user_id()
      and c.active
      and c.studio_id = app.sales_studio_id()
$$;

------------------------------------------------------------------------------------------
-- C3: a close saved on the wrap-up card counts as "not going ahead", with its reason
------------------------------------------------------------------------------------------
-- The wrap-up writes one 'call' timeline entry; when it closes the person it now carries the
-- lost reason (data.lost_reason). Numbers counted "not going ahead" and its reasons from
-- 'status' entries only (0062, 0063), so most closes, which are saved on the card, were never
-- counted. A 'call' entry with a reason now counts, as 0063 did for MS and DC.

-- The range index of the numbers' timeline read, widened to those call entries (the predicate
-- is repeated word for word in the queries so the planner can use it).
drop index app.sales_timeline_lead_idx;
create index sales_timeline_lead_idx on app.sales_timeline (studio_id, at)
    where kind in ('status', 'onboarded')
       or (kind = 'call' and (data ->> 'to') in ('MS', 'DC')
           and (data ->> 'from') is distinct from (data ->> 'to'))
       or (kind = 'call' and coalesce(data ->> 'lost_reason', '') <> '');

create or replace function app.sales_numbers_core(p_studio uuid, p_from date, p_to date, p_by text, p_rep uuid)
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
        where t.studio_id = $1
          and (t.kind in ('status', 'onboarded')
               or (t.kind = 'call' and (t.data ->> 'to') in ('MS', 'DC')
                   and (t.data ->> 'from') is distinct from (t.data ->> 'to'))
               or (t.kind = 'call' and coalesce(t.data ->> 'lost_reason', '') <> ''))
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
               count(*) filter (where kind in ('status', 'call') and data ->> 'to' = 'MS') as meetings,
               count(*) filter (where kind in ('status', 'call') and data ->> 'to' = 'DC') as discovery_done,
               count(distinct coalesce(company_id, person_id)) filter (where kind = 'onboarded') as onboarded,
               count(*) filter (where kind in ('status', 'call') and coalesce(data ->> 'lost_reason', '') <> '') as not_going_ahead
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

-- Reasons for "not going ahead" in the range, most common first: status and call entries.
create or replace function app.sales_numbers_reasons_core(p_studio uuid, p_from date, p_to date, p_rep uuid)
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
    group by 1
    order by 2 desc, 1
$$;
