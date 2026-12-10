-- Sales redesign, Part 2: statuses (10 Dec 2026). Expand-only.
--
-- A status keeps its key (`code`): it never changes after creation, and everything stored keeps
-- naming it (people, the timeline's data, the numbers, the tool's own rules). What people see
-- and edit is the new shown code (`short_code`, 1 to 12 of A-Z, 0-9 and _, unique in the
-- studio) and the name (`label`). Changing a code is an update of one row.
--
-- Any status can be removed except the nine the tool relies on (UNKNOWN, NR, RE, NNF, MS, CO,
-- DC, FU, CB); its people move to another status in the same transaction (`app.sales_status_remove`),
-- never to MS, DC or CO (set one person at a time: a meeting needs its time, both count in the
-- numbers, CO is reached by onboarding).

alter table app.sales_statuses add column short_code text;

-- Backfill: the key, cut to 12 (the one seeded key longer than that reads DC_IRREL).
update app.sales_statuses
set short_code = case when code = 'DC_IRRELEVANT' then 'DC_IRREL' else left(code, 12) end;

-- Two long custom keys that cut to the same 12 characters: a digit for the later one.
do $$
declare
    r record;
    n int;
    cand text;
begin
    for r in
        select s.studio_id, s.code from app.sales_statuses s
        where exists (select 1 from app.sales_statuses o
                      where o.studio_id = s.studio_id and o.short_code = s.short_code
                        and o.code < s.code)
        order by s.studio_id, s.code
    loop
        n := 2;
        loop
            cand := left(r.code, 12 - length(n::text)) || n::text;
            exit when not exists (select 1 from app.sales_statuses
                                  where studio_id = r.studio_id and short_code = cand);
            n := n + 1;
        end loop;
        update app.sales_statuses set short_code = cand
        where studio_id = r.studio_id and code = r.code;
    end loop;
end
$$;

alter table app.sales_statuses alter column short_code set not null;
alter table app.sales_statuses add constraint sales_statuses_short_code_check
    check (short_code ~ '^[A-Z0-9_]{1,12}$');
create unique index sales_statuses_short_code_idx on app.sales_statuses (studio_id, short_code);

-- A row written without a shown code (an older writer) shows its key.
create function app.sales_statuses_short_code() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if new.short_code is null then
        new.short_code := left(new.code, 12);
    end if;
    return new;
end
$$;
create trigger sales_statuses_short_code before insert on app.sales_statuses
    for each row execute function app.sales_statuses_short_code();
revoke all on function app.sales_statuses_short_code() from public;
grant execute on function app.sales_statuses_short_code() to xp_app;

-- The seed of a new studio, with its shown codes.
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, short_code, label, lane, colour, needs_follow_up, position,
         quick_button, builtin)
    select p_studio, v.code, v.short_code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true
    from (values
        ('UNKNOWN',       'UNKNOWN',    'Unknown',                 'working', 'gray',      false,  0, false),
        ('NC',            'NC',         'Not contactable',         'working', 'blue',      false,  1, false),
        ('CB',            'CB',         'Call back',               'working', 'yellow',    true,   2, true),
        ('FU',            'FU',         'Fresh unqualified lead',  'working', 'orange',    true,   3, false),
        ('FP',            'FP',         'Future prospect',         'working', 'turquoise', true,   4, true),
        ('FOK',           'FOK',        'Find other KDM',          'working', 'green',     false,  5, true),
        ('MB',            'MB',         'Mail brochure',           'working', 'green',     true,   6, false),
        ('DC',            'DC',         'Discovery call done',     'working', 'red',       false,  7, true),
        ('NR',            'NR',         'No response',             'working', 'gray',      false,  8, false),
        ('MS',            'MS',         'Meeting scheduled',       'meeting', 'pink',      false,  9, true),
        ('CO',            'CO',         'Company onboarded',       'closed',  'purple',    false, 10, false),
        ('NI',            'NI',         'Not interested',          'closed',  'red',       false, 11, true),
        ('NNF',           'NNF',        'No number found',         'closed',  'gray',      false, 12, false),
        ('NS',            'NS',         'NS',                      'closed',  'gray',      false, 13, false),
        ('IN',            'IN',         'International number',    'closed',  'purple',    false, 14, false),
        ('IRRELEVANT',    'IRRELEVANT', 'Irrelevant',              'closed',  'gray',      false, 15, false),
        ('LO',            'LO',         'Left org',                'closed',  'red',       false, 16, false),
        ('UNFIT',         'UNFIT',      'Unfit',                   'closed',  'red',       false, 17, false),
        ('RE',            'RE',         'Repetitive entry',        'closed',  'orange',    false, 18, false),
        ('DC_IRRELEVANT', 'DC_IRREL',   'DC irrelevant',           'closed',  'gray',      false, 19, false),
        ('COLD',          'COLD',       'Cold',                    'closed',  'sky',       false, 20, false)
    ) as v (code, short_code, label, lane, colour, fu, pos, quick)
    on conflict (studio_id, code) do nothing
$$;

-- How many people are on a status in the context's studio, whoever owns them (the settings
-- screen's "Move its N people to…"). Holders of `sales.settings` only; anyone else gets null.
create function app.sales_status_people(p_code text) returns bigint
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case when app.sales_has_cap('sales.settings')
                then (select count(*) from app.sales_people
                      where studio_id = app.sales_studio_id() and status = p_code)
           end
$$;
revoke all on function app.sales_status_people(text) from public;
grant execute on function app.sales_status_people(text) to xp_app;

-- Remove status `p_code` of the context's studio, moving its people (whoever owns them) to
-- `p_move_to` first: one Status timeline entry each, written with the names of the day, and
-- the people's lane follows the new status (a closed one clears follow-ups and retries).
-- Staged import rows that named it (Apollo rows carry a status) name the new one. Holders of
-- `sales.settings` only; refuses one of the nine, and a `p_move_to` that is the same status,
-- absent, hidden, or MS, DC or CO. The API locks the status rows first. Answers the people
-- moved.
create function app.sales_status_remove(p_code text, p_move_to text, p_at timestamptz)
returns table (moved_person uuid, moved_owner uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_actor uuid := app.current_user_id();
    v_from app.sales_statuses;
    v_to app.sales_statuses;
    v_ids uuid[] := '{}';
    v_owners uuid[] := '{}';
begin
    if v_studio is null or not app.sales_has_cap('sales.settings') then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_code in ('UNKNOWN', 'NR', 'RE', 'NNF', 'MS', 'CO', 'DC', 'FU', 'CB') then
        raise exception 'system_status' using errcode = '23514';
    end if;
    select * into v_from from app.sales_statuses where studio_id = v_studio and code = p_code;
    if not found then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_move_to is not null then
        select * into v_to from app.sales_statuses
        where studio_id = v_studio and code = p_move_to and code <> p_code and not hidden
          and code not in ('MS', 'DC', 'CO');
        if not found then
            raise exception 'invalid_move_to' using errcode = '23514';
        end if;
    end if;
    if p_move_to is not null then
        with moved as (
            update app.sales_people p
            set status = v_to.code,
                lane = v_to.lane,
                follow_up_on = case when v_to.lane = 'closed' then null else p.follow_up_on end,
                follow_up_time = case when v_to.lane = 'closed' then null else p.follow_up_time end,
                next_try_at = case when v_to.lane = 'closed' then null else p.next_try_at end,
                last_activity_at = greatest(p.last_activity_at, p_at),
                updated_at = p_at
            where p.studio_id = v_studio and p.status = p_code
            returning p.id, p.owner_id
        )
        select coalesce(array_agg(m.id), '{}'), coalesce(array_agg(m.owner_id), '{}')
        into v_ids, v_owners
        from moved m;
        insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
        select v_studio, i, p_at, v_actor, 'status',
               format('Status changed from %s to %s: the status %s was removed',
                      v_from.label, v_to.label, v_from.label),
               jsonb_build_object('from', v_from.code, 'to', v_to.code,
                                  'from_label', v_from.label, 'to_label', v_to.label,
                                  'removed', true)
        from unnest(v_ids) as i;
        update app.sales_import_rows
        set data = jsonb_set(data, '{mapped,status}', to_jsonb(v_to.code))
        where studio_id = v_studio and data #>> '{mapped,status}' = p_code;
    end if;
    delete from app.sales_statuses where studio_id = v_studio and code = p_code;
    return query select * from unnest(v_ids, v_owners);
end
$$;
revoke all on function app.sales_status_remove(text, text, timestamptz) from public;
grant execute on function app.sales_status_remove(text, text, timestamptz) to xp_app;

-- Is `p_code` taken as a key in the context's studio: a status has it, or the timeline ever
-- named it (a removed status's key is not given to a new one, so old entries keep pointing at
-- what they meant). True for anyone without `sales.settings`.
create function app.sales_status_key_used(p_code text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select not app.sales_has_cap('sales.settings')
        or exists (select 1 from app.sales_statuses
                   where studio_id = app.sales_studio_id() and code = p_code)
        or exists (select 1 from app.sales_timeline
                   where studio_id = app.sales_studio_id() and kind in ('status', 'call')
                     and (data ->> 'to' = p_code or data ->> 'from' = p_code))
$$;
revoke all on function app.sales_status_key_used(text) from public;
grant execute on function app.sales_status_key_used(text) to xp_app;

-- A status's lane changes, and its people (whoever owns them) go with it, as a removal moves
-- them: a closed lane clears follow-up date and time and the next try. One Status timeline entry
-- per person (the name and lanes of the day). Refused for the nine (their lane is fixed) and,
-- while people are on the status, for the meeting lane: they would have no meeting time
-- (`meeting_lane_has_people`). Holders of `sales.settings` only. Answers the people moved.
create function app.sales_status_relane(p_code text, p_lane text, p_at timestamptz)
returns table (moved_person uuid, moved_owner uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_actor uuid := app.current_user_id();
    v_status app.sales_statuses;
    v_ids uuid[] := '{}';
    v_owners uuid[] := '{}';
begin
    if v_studio is null or not app.sales_has_cap('sales.settings') then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_code in ('UNKNOWN', 'NR', 'RE', 'NNF', 'MS', 'CO', 'DC', 'FU', 'CB') then
        raise exception 'lane_fixed' using errcode = '23514';
    end if;
    select * into v_status from app.sales_statuses
    where studio_id = v_studio and code = p_code for no key update;
    if not found then
        raise exception 'sales_not_found' using errcode = 'P0002';
    end if;
    if p_lane = v_status.lane then
        return;
    end if;
    if p_lane = 'meeting' and exists (select 1 from app.sales_people
                                      where studio_id = v_studio and status = p_code) then
        raise exception 'meeting_lane_has_people' using errcode = '23514';
    end if;
    update app.sales_statuses set lane = p_lane where studio_id = v_studio and code = p_code;
    with moved as (
        update app.sales_people p
        set lane = p_lane,
            follow_up_on = case when p_lane = 'closed' then null else p.follow_up_on end,
            follow_up_time = case when p_lane = 'closed' then null else p.follow_up_time end,
            next_try_at = case when p_lane = 'closed' then null else p.next_try_at end,
            last_activity_at = greatest(p.last_activity_at, p_at),
            updated_at = p_at
        where p.studio_id = v_studio and p.status = p_code
        returning p.id, p.owner_id
    )
    select coalesce(array_agg(m.id), '{}'), coalesce(array_agg(m.owner_id), '{}')
    into v_ids, v_owners
    from moved m;
    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select v_studio, i, p_at, v_actor, 'status',
           case when p_lane = 'closed'
                then format('%s now counts as closed: the follow-up and next try were cleared',
                            v_status.label)
                else format('%s now counts as %s', v_status.label, p_lane)
           end,
           jsonb_build_object('from', v_status.code, 'to', v_status.code,
                              'from_label', v_status.label, 'to_label', v_status.label,
                              'lane_from', v_status.lane, 'lane_to', p_lane,
                              'lane_changed', true)
    from unnest(v_ids) as i;
    return query select * from unnest(v_ids, v_owners);
end
$$;
revoke all on function app.sales_status_relane(text, text, timestamptz) from public;
grant execute on function app.sales_status_relane(text, text, timestamptz) to xp_app;
