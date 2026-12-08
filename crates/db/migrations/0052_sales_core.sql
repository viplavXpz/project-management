-- Sales CRM, Wave 0 Task 2 (contract C2): lists, companies, people, phones, statuses.
--
-- Row-level security (contract C1):
-- * sales_people: the sales lead (sales.see_all) and the sales system context see every row of
--   the studio; a rep sees rows they own, plus people lane B lets them cover
--   (app.sales_extra_person_ids()).
-- * sales_companies: the same owner test, or a visible person works there. Writes need the
--   owner test (a rep never writes a company through a covered person).
-- * Child tables keyed by person (phones; and 0053's timeline, calls, attachments): visible
--   when the person is.
--
-- The sales system context: background jobs and provider callbacks have no user. They run in
-- db::sales::with_system, which sets `app.sales_system` to the studio id (and no user), and the
-- helpers below treat that context as "sees the whole studio". Like `app.user_id`, the setting
-- is only ever set by the server's own code.

create extension if not exists pg_trgm with schema public;

------------------------------------------------------------------------------------------
-- Context helpers
------------------------------------------------------------------------------------------
create function app.sales_system_studio() returns uuid
language sql stable
as $$
    select nullif(current_setting('app.sales_system', true), '')::uuid
$$;

-- The studio of the sales context: the user's, or the system context's.
create function app.sales_studio_id() returns uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(app.current_studio_id(),
                    case when app.current_user_id() is null then app.sales_system_studio() end)
$$;

-- Redefined: the system context sees everything of its studio too.
create or replace function app.sales_sees_all() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select (app.current_user_id() is null and app.sales_system_studio() is not null)
        or app.sales_has_cap('sales.see_all')
$$;

-- People a rep sees beyond their own (cover for an away colleague). Empty here; lane B owns
-- the body (migration 0057). Definer, so the policy that calls it does not recurse.
create function app.sales_extra_person_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select null::uuid where false
$$;

------------------------------------------------------------------------------------------
-- Lists
------------------------------------------------------------------------------------------
create table app.sales_lists (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    name       text not null check (btrim(name) <> ''),
    priority   int not null default 100,
    source     text not null default 'manual' check (source in ('apollo', 'sheet', 'twenty', 'manual')),
    twenty_id  text null,
    created_at timestamptz not null default now(),
    unique (id, studio_id),
    unique (studio_id, name)
);
create unique index sales_lists_twenty_idx on app.sales_lists (studio_id, twenty_id)
    where twenty_id is not null;

------------------------------------------------------------------------------------------
-- Companies
------------------------------------------------------------------------------------------
create table app.sales_companies (
    id                uuid primary key default uuidv7(),
    studio_id         uuid not null references app.studios (id),
    name              text not null check (btrim(name) <> ''),
    website           text null,
    location          text null,
    country           char(2) null check (country ~ '^[A-Z]{2}$'),
    segment           text null,
    sub_segment       text null,
    owner_id          uuid null,
    client_company_id uuid null,
    notes             text null,
    twenty_id         text null,
    created_at        timestamptz not null default now(),
    updated_at        timestamptz not null default now(),
    unique (id, studio_id),
    foreign key (owner_id, studio_id) references app.users (id, studio_id),
    foreign key (client_company_id, studio_id) references app.client_companies (id, studio_id)
);
create index sales_companies_owner_idx on app.sales_companies (studio_id, owner_id);
create index sales_companies_name_trgm on app.sales_companies
    using gin (lower(name) public.gin_trgm_ops);
create unique index sales_companies_twenty_idx on app.sales_companies (studio_id, twenty_id)
    where twenty_id is not null;

------------------------------------------------------------------------------------------
-- Statuses (design §6.2): data, so the sales lead can rename, hide, reorder or add.
------------------------------------------------------------------------------------------
create table app.sales_statuses (
    studio_id       uuid not null references app.studios (id),
    code            text not null check (code ~ '^[A-Z][A-Z0-9_]*$'),
    label           text not null check (btrim(label) <> ''),
    lane            text not null check (lane in ('working', 'meeting', 'closed')),
    colour          text not null default 'gray',
    needs_follow_up boolean not null default false,
    position        int not null default 0,
    quick_button    boolean not null default false,
    hidden          boolean not null default false,
    -- The 21 codes of the design; lane A may add custom ones (deletable), never delete these.
    builtin         boolean not null default false,
    primary key (studio_id, code)
);

-- Seed (idempotent) for one studio. Labels and colours from the old CRM.
create or replace function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    insert into app.sales_statuses
        (studio_id, code, label, lane, colour, needs_follow_up, position, quick_button, builtin)
    select p_studio, v.code, v.label, v.lane, v.colour, v.fu, v.pos, v.quick, true
    from (values
        ('UNKNOWN',       'Unknown',                 'working', 'gray',      false,  0, false),
        ('NC',            'Not contactable',         'working', 'blue',      false,  1, false),
        ('CB',            'Call back',               'working', 'yellow',    true,   2, true),
        ('FU',            'Fresh unqualified lead',  'working', 'orange',    true,   3, false),
        ('FP',            'Future prospect',         'working', 'turquoise', true,   4, true),
        ('FOK',           'Find other KDM',          'working', 'green',     false,  5, true),
        ('MB',            'Mail brochure',           'working', 'green',     true,   6, false),
        ('DC',            'Discovery call done',     'working', 'red',       false,  7, true),
        ('NR',            'No response',             'working', 'gray',      false,  8, false),
        ('MS',            'Meeting scheduled',       'meeting', 'pink',      false,  9, true),
        ('CO',            'Company onboarded',       'closed',  'purple',    false, 10, false),
        ('NI',            'Not interested',          'closed',  'red',       false, 11, true),
        ('NNF',           'No number found',         'closed',  'gray',      false, 12, false),
        ('NS',            'NS',                      'closed',  'gray',      false, 13, false),
        ('IN',            'International number',    'closed',  'purple',    false, 14, false),
        ('IRRELEVANT',    'Irrelevant',              'closed',  'gray',      false, 15, false),
        ('LO',            'Left org',                'closed',  'red',       false, 16, false),
        ('UNFIT',         'Unfit',                   'closed',  'red',       false, 17, false),
        ('RE',            'Repetitive entry',        'closed',  'orange',    false, 18, false),
        ('DC_IRRELEVANT', 'DC irrelevant',           'closed',  'gray',      false, 19, false),
        ('COLD',          'Cold',                    'closed',  'sky',       false, 20, false)
    ) as v (code, label, lane, colour, fu, pos, quick)
    on conflict (studio_id, code) do nothing
$$;

select app.sales_seed_studio(id) from app.studios;

------------------------------------------------------------------------------------------
-- People
------------------------------------------------------------------------------------------
create table app.sales_people (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    company_id       uuid null,
    owner_id         uuid null,
    name             text not null check (btrim(name) <> ''),
    job_title        text null,
    email            public.citext null,
    linkedin_url     text null,
    location         text null,
    country          char(2) null check (country ~ '^[A-Z]{2}$'),
    time_zone        text null,
    status           text not null default 'UNKNOWN',
    lane             text not null default 'working' check (lane in ('working', 'meeting', 'closed')),
    follow_up_on     date null,
    follow_up_time   time null,
    meeting_at       timestamptz null,
    meeting_remarks  text null,
    lost_reason      text null,
    lead_date        date null,
    data_source      text null,
    lead_category    text null,
    list_id          uuid null,
    apollo_id        text null,
    do_not_contact   boolean not null default false,
    whatsapp_opt_out boolean not null default false,
    email_opt_out    boolean not null default false,
    email_bounced    boolean not null default false,
    -- Retry (lane B)
    tries            int not null default 0 check (tries >= 0),
    last_try_at      timestamptz null,
    next_try_at      timestamptz null,
    parked_at        timestamptz null,
    -- Inbox (lane D owns the flags' life; shared helpers raise and clear them)
    needs_whatsapp_at timestamptz null,
    needs_email_at    timestamptz null,
    needs_call_at     timestamptz null,
    -- The newest wait per channel: Done clears only when it is no newer than what was read.
    needs_whatsapp_last_at timestamptz null,
    needs_email_last_at    timestamptz null,
    needs_call_last_at     timestamptz null,
    needs_preview     text null,
    -- Activity
    last_call_at     timestamptz null,
    last_activity_at timestamptz null,
    twenty_id        text null,
    created_at       timestamptz not null default now(),
    updated_at       timestamptz not null default now(),
    unique (id, studio_id),
    foreign key (company_id, studio_id) references app.sales_companies (id, studio_id),
    foreign key (owner_id, studio_id) references app.users (id, studio_id),
    foreign key (list_id, studio_id) references app.sales_lists (id, studio_id),
    foreign key (studio_id, status) references app.sales_statuses (studio_id, code)
);
create index sales_people_follow_up_idx on app.sales_people (studio_id, owner_id, lane, follow_up_on);
create index sales_people_retry_idx on app.sales_people (studio_id, owner_id, next_try_at)
    where parked_at is null;
create index sales_people_inbox_idx on app.sales_people (studio_id, owner_id)
    where needs_whatsapp_at is not null or needs_email_at is not null or needs_call_at is not null;
create index sales_people_status_idx on app.sales_people (studio_id, status);
create index sales_people_list_idx on app.sales_people (studio_id, list_id);
create index sales_people_company_idx on app.sales_people (company_id);
create index sales_people_email_idx on app.sales_people (studio_id, email) where email is not null;
create index sales_people_name_trgm on app.sales_people using gin (lower(name) public.gin_trgm_ops);
create unique index sales_people_twenty_idx on app.sales_people (studio_id, twenty_id)
    where twenty_id is not null;
create index sales_people_apollo_idx on app.sales_people (studio_id, apollo_id)
    where apollo_id is not null;

-- A person at a company is owned by the company's owner (one rep per company, design §5).
-- A person (not the sales lead, Admin or the system context) may only place someone at a
-- company they own: otherwise the company would show through the person. A company that does
-- not exist or may not be used answers `sales_not_found` (the API's 404).
create function app.sales_people_company_owner() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_owner uuid;
    v_found boolean := false;
begin
    if new.company_id is null then
        return new;
    end if;
    select true, c.owner_id into v_found, v_owner
    from app.sales_companies c
    where c.id = new.company_id and c.studio_id = new.studio_id;
    if not coalesce(v_found, false) then
        raise exception 'sales_not_found' using errcode = '23503';
    end if;
    if app.current_user_id() is not null
       and not app.sales_sees_all()
       and v_owner is distinct from app.current_user_id() then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    new.owner_id := v_owner;
    return new;
end
$$;
create trigger sales_people_company_owner
    before insert or update of company_id, owner_id on app.sales_people
    for each row execute function app.sales_people_company_owner();

------------------------------------------------------------------------------------------
-- Phones
------------------------------------------------------------------------------------------
create table app.sales_phones (
    id         uuid primary key default uuidv7(),
    studio_id  uuid not null references app.studios (id),
    person_id  uuid not null,
    -- E.164 when valid; for an invalid number kept from an import, the raw text (valid false).
    e164       text not null check (btrim(e164) <> ''),
    is_main    boolean not null default false,
    raw        text null,
    valid      boolean not null default true,
    created_at timestamptz not null default now(),
    check (not valid or e164 ~ '^\+[1-9][0-9]{6,14}$'),
    foreign key (person_id, studio_id) references app.sales_people (id, studio_id) on delete cascade
);
create unique index sales_phones_one_main on app.sales_phones (person_id) where is_main;
create index sales_phones_e164_idx on app.sales_phones (studio_id, e164);
create index sales_phones_person_idx on app.sales_phones (person_id);

------------------------------------------------------------------------------------------
-- Row-level security
------------------------------------------------------------------------------------------
alter table app.sales_lists enable row level security;
alter table app.sales_lists force row level security;
alter table app.sales_companies enable row level security;
alter table app.sales_companies force row level security;
alter table app.sales_people enable row level security;
alter table app.sales_people force row level security;
alter table app.sales_phones enable row level security;
alter table app.sales_phones force row level security;
alter table app.sales_statuses enable row level security;
alter table app.sales_statuses force row level security;

create policy owner_all on app.sales_lists     as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_companies as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_people    as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_phones    as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.sales_statuses  as permissive for all to xp_migrator using (true) with check (true);

-- Lists and statuses: every sales user reads them; the sales lead's capabilities write them.
create policy app_select on app.sales_lists as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_lists as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.import'))))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.import'))));

create policy app_select on app.sales_statuses as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or (select app.sales_has_cap('sales.use'))));
create policy app_write on app.sales_statuses as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_has_cap('sales.settings')))
    with check (studio_id = (select app.sales_studio_id()) and (select app.sales_has_cap('sales.settings')));

-- People.
create policy app_all on app.sales_people as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or owner_id in (select app.sales_visible_owner_ids())
                or id in (select app.sales_extra_person_ids())))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all())
                     or owner_id in (select app.sales_visible_owner_ids())
                     or id in (select app.sales_extra_person_ids())));

-- Companies: read through the owner or a visible person; write through the owner only.
create policy app_select on app.sales_companies as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or owner_id in (select app.sales_visible_owner_ids())
                or exists (select 1 from app.sales_people p where p.company_id = sales_companies.id)));
create policy app_write on app.sales_companies as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all()) or owner_id in (select app.sales_visible_owner_ids())))
    with check (studio_id = (select app.sales_studio_id())
                and ((select app.sales_sees_all()) or owner_id in (select app.sales_visible_owner_ids())));

-- Phones: through the person.
create policy app_all on app.sales_phones as permissive for all to xp_app
    using (studio_id = (select app.sales_studio_id())
           and exists (select 1 from app.sales_people p where p.id = person_id))
    with check (studio_id = (select app.sales_studio_id())
                and exists (select 1 from app.sales_people p where p.id = person_id));

grant select, insert, update, delete on app.sales_lists to xp_app;
grant select, insert, update, delete on app.sales_companies to xp_app;
grant select, insert, update, delete on app.sales_people to xp_app;
grant select, insert, update, delete on app.sales_phones to xp_app;
grant select, insert, update, delete on app.sales_statuses to xp_app;

revoke all on function app.sales_system_studio() from public;
revoke all on function app.sales_studio_id() from public;
revoke all on function app.sales_extra_person_ids() from public;
revoke all on function app.sales_people_company_owner() from public;
grant execute on function app.sales_people_company_owner() to xp_app;
grant execute on function app.sales_system_studio() to xp_app;
grant execute on function app.sales_studio_id() to xp_app;
grant execute on function app.sales_extra_person_ids() to xp_app;
