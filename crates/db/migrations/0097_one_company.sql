-- One company record (design docs/superpowers/specs/2026-12-11-one-company-design.md, with its
-- "15 Dec" section): the studio's clients and sales' companies become one record.
--
-- * app.companies is the company: one id, one name, from prospect to client. It takes the ids
--   of app.client_companies and app.sales_companies, so projects, sign-in people, sales people
--   and import rows keep pointing at the same id.
-- * app.company_sales is the sales part (segment, notes, the Twenty id), readable by Admins and
--   sales only. A company has no owner (15 Dec): a rep reads a company and its sales part when
--   they have a person at it (or cover one), or added it; the sales lead and Admins read all.
-- * xp_app may only read both tables: every write goes through a definer function below that
--   holds the rule.
-- * Expand-only: for one release app.client_companies mirrors a new row into app.companies
--   (a New project pressed during a deploy) and app.sales_companies refuses writes
--   (company_moved). Both go in the clean-up release.

------------------------------------------------------------------------------------------
-- 1. The tables
------------------------------------------------------------------------------------------
create table app.companies (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    name         text not null check (btrim(name) <> ''),
    website      text null,
    location     text null,
    country      char(2) null check (country ~ '^[A-Z]{2}$'),
    -- Null: a prospect. Set once, when the first project is made for it; never cleared.
    client_since timestamptz null,
    created_at   timestamptz not null default now(),
    updated_at   timestamptz not null default now(),
    unique (id, studio_id)
);
-- Client names are unique (any letter case); prospects may share a name, as imports make them.
create unique index companies_client_name_key on app.companies (studio_id, lower(name))
    where client_since is not null;
create index companies_name_sort_idx on app.companies (studio_id, lower(name), id);
create index companies_name_trgm on app.companies using gin (lower(name) public.gin_trgm_ops);

create table app.company_sales (
    company_id  uuid primary key,
    studio_id   uuid not null references app.studios (id),
    segment     text null,
    sub_segment text null,
    notes       text null,
    twenty_id   text null,
    -- Twenty ids of companies merged into this one: the copy from Twenty finds it by them too,
    -- so a merged duplicate is never brought back.
    merged_twenty_ids text[] not null default '{}',
    -- The person who added the company in sales: they see it while it has nobody at it.
    added_by    uuid null,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    foreign key (company_id, studio_id) references app.companies (id, studio_id) on delete cascade,
    foreign key (added_by, studio_id) references app.users (id, studio_id)
);
create unique index company_sales_twenty_idx on app.company_sales (studio_id, twenty_id)
    where twenty_id is not null;
create index company_sales_added_by_idx on app.company_sales (added_by) where added_by is not null;

------------------------------------------------------------------------------------------
-- 2. Who sees which company (sales)
------------------------------------------------------------------------------------------
-- The companies the context user reaches through sales: where they see a person (their own,
-- or one they cover) and the ones they added. Definer, so the policies that call it do not
-- recurse; computed once per statement.
create function app.sales_visible_company_ids() returns setof uuid
language sql stable security definer rows 50
set search_path = app, pg_temp
as $$
    select p.company_id
    from app.sales_people p
    where p.company_id is not null
      and p.studio_id = app.sales_studio_id()
      and (p.owner_id in (select app.sales_visible_owner_ids())
           or p.id in (select app.sales_extra_person_ids()))
    union
    select s.company_id
    from app.company_sales s
    where s.added_by = app.current_user_id()
      and s.studio_id = app.sales_studio_id()
      and app.sales_has_cap('sales.use')
      and not exists (select 1 from app.sales_people p where p.company_id = s.company_id)
$$;

-- Does the context user reach this company through sales (or see all of sales)?
create function app.company_visible_to_sales(p_company uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_sees_all()
        or exists (select 1 from app.sales_visible_company_ids() v(id) where v.id = p_company)
$$;

------------------------------------------------------------------------------------------
-- 3. Row-level security: read only
------------------------------------------------------------------------------------------
alter table app.companies enable row level security;
alter table app.companies force row level security;
alter table app.company_sales enable row level security;
alter table app.company_sales force row level security;

create policy owner_all on app.companies as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.company_sales as permissive for all to xp_migrator using (true) with check (true);

-- A company: every client for the studio side; a client's person their own; prospects only
-- through sales (the sales lead and Admins all of them).
create policy app_select on app.companies as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or (client_since is not null and (select app.current_side()) = 'studio')
                or id in (select app.my_company_ids())
                or id in (select app.sales_visible_company_ids())));

-- The sales part: Admins and sales only.
create policy app_select on app.company_sales as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id())
           and ((select app.sales_sees_all())
                or company_id in (select app.sales_visible_company_ids())));

grant select on app.companies to xp_app;
grant select on app.company_sales to xp_app;

-- The notifier words a notice with the company's name, as it did with app.client_companies.
create policy notifier_select on app.companies as permissive for select to xp_notifier using (true);
grant select on app.companies to xp_notifier;

------------------------------------------------------------------------------------------
-- 4. The move
------------------------------------------------------------------------------------------
-- A client linked from two sales companies cannot become one record: stop, naming them.
do $$
declare
    v_bad text;
begin
    select string_agg(format('client %s is linked from sales companies %s', client_company_id,
                             array_to_string(ids, ', ')), '; ')
    into v_bad
    from (select client_company_id, array_agg(id order by id) as ids
          from app.sales_companies
          where client_company_id is not null
          group by client_company_id
          having count(*) > 1) d;
    if v_bad is not null then
        raise exception 'one_company: % (merge them by hand first)', v_bad;
    end if;
end
$$;

-- The one-rep-per-company rule goes (15 Dec): a person's owner is their own.
drop trigger sales_people_company_owner on app.sales_people;
drop function app.sales_people_company_owner();

-- The foreign keys to the old tables go before anything moves.
do $$
declare
    r record;
begin
    for r in
        select c.conrelid::regclass::text as tbl, c.conname
        from pg_constraint c
        where c.contype = 'f'
          and c.confrelid in ('app.client_companies'::regclass, 'app.sales_companies'::regclass)
          and c.conrelid in ('app.projects'::regclass, 'app.client_users'::regclass,
                             'app.sales_people'::regclass, 'app.sales_import_companies'::regclass)
    loop
        execute format('alter table %s drop constraint %I', r.tbl, r.conname);
    end loop;
end
$$;

-- Every client, with its id: a client since it was made.
insert into app.companies (id, studio_id, name, client_since, created_at, updated_at)
select id, studio_id, name, created_at, created_at, created_at
from app.client_companies;

-- Every sales company with no link: a prospect with the sales company's own id.
insert into app.companies (id, studio_id, name, website, location, country, client_since,
                           created_at, updated_at)
select id, studio_id, name, website, location, country, null, created_at, updated_at
from app.sales_companies
where client_company_id is null;

-- A linked sales company: its details fill the client's empty ones.
update app.companies co
set website = coalesce(nullif(btrim(co.website), ''), sc.website),
    location = coalesce(nullif(btrim(co.location), ''), sc.location),
    country = coalesce(co.country, sc.country),
    updated_at = greatest(co.updated_at, sc.updated_at)
from app.sales_companies sc
where sc.client_company_id = co.id;

-- The sales part of every sales company, on the record it became. The owner of a company
-- becomes the one who added it: they keep seeing it while it has nobody at it.
insert into app.company_sales (company_id, studio_id, segment, sub_segment, notes, twenty_id,
                               added_by, created_at, updated_at)
select coalesce(sc.client_company_id, sc.id), sc.studio_id, sc.segment, sc.sub_segment, sc.notes,
       sc.twenty_id, sc.owner_id, sc.created_at, sc.updated_at
from app.sales_companies sc;

-- People and import rows of a linked sales company move to the client's id.
update app.sales_people p
set company_id = sc.client_company_id
from app.sales_companies sc
where sc.client_company_id is not null and p.company_id = sc.id;
update app.sales_import_companies ic
set company_id = sc.client_company_id
from app.sales_companies sc
where sc.client_company_id is not null and ic.company_id = sc.id;

-- The foreign keys now point at the one record.
alter table app.projects add constraint projects_client_company_id_studio_id_fkey
    foreign key (client_company_id, studio_id) references app.companies (id, studio_id);
alter table app.client_users add constraint client_users_client_company_id_studio_id_fkey
    foreign key (client_company_id, studio_id) references app.companies (id, studio_id);
alter table app.sales_people add constraint sales_people_company_id_studio_id_fkey
    foreign key (company_id, studio_id) references app.companies (id, studio_id);
alter table app.sales_import_companies add constraint sales_import_companies_company_id_studio_id_fkey
    foreign key (company_id, studio_id) references app.companies (id, studio_id) on delete cascade;

------------------------------------------------------------------------------------------
-- 5. The old tables, for one release
------------------------------------------------------------------------------------------
-- A client made by the previous release's code during the deploy also becomes a company.
create function app.client_companies_mirror() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.companies (id, studio_id, name, client_since, created_at, updated_at)
    values (new.id, new.studio_id, new.name, new.created_at, new.created_at, new.created_at)
    on conflict (id) do nothing;
    return new;
end
$$;
revoke all on function app.client_companies_mirror() from public;
create trigger client_companies_mirror
    after insert on app.client_companies
    for each row execute function app.client_companies_mirror();

-- Nothing writes the old sales companies any more.
create function app.sales_companies_moved() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    raise exception 'company_moved' using errcode = '42501',
        hint = 'Companies are in app.companies and app.company_sales now.';
end
$$;
revoke all on function app.sales_companies_moved() from public;
create trigger sales_companies_moved
    before insert or update or delete on app.sales_companies
    for each statement execute function app.sales_companies_moved();

------------------------------------------------------------------------------------------
-- 5b. The copy from Twenty (it logs in as the schema owner): one row per company it brings, a
-- company and its sales part, matched on the Twenty id. Never granted to xp_app.
------------------------------------------------------------------------------------------
create view app.company_rows as
select c.id, c.studio_id, c.name, c.website, c.location, c.country, c.client_since,
       c.created_at, c.updated_at, s.segment, s.sub_segment, s.notes, s.twenty_id,
       s.merged_twenty_ids
from app.companies c
join app.company_sales s on s.company_id = c.id;
revoke all on app.company_rows from public;

create function app.company_rows_write() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if tg_op = 'INSERT' then
        insert into app.companies (studio_id, name, website, location, country, client_since,
                                   created_at, updated_at)
        values (new.studio_id, new.name, new.website, new.location, new.country, null,
                coalesce(new.created_at, now()), coalesce(new.updated_at, now()))
        returning id into new.id;
        insert into app.company_sales (company_id, studio_id, segment, sub_segment, notes,
                                       twenty_id, created_at, updated_at)
        values (new.id, new.studio_id, new.segment, new.sub_segment, new.notes, new.twenty_id,
                coalesce(new.created_at, now()), now());
        return new;
    end if;
    update app.companies
    set name = new.name, website = new.website, location = new.location, country = new.country,
        updated_at = now()
    where id = old.id;
    update app.company_sales
    set segment = new.segment, sub_segment = new.sub_segment, notes = new.notes,
        twenty_id = new.twenty_id, updated_at = now()
    where company_id = old.id;
    return new;
end
$$;
revoke all on function app.company_rows_write() from public;
create trigger company_rows_write
    instead of insert or update on app.company_rows
    for each row execute function app.company_rows_write();

------------------------------------------------------------------------------------------
-- 6. Writes, each with its rule
------------------------------------------------------------------------------------------
-- Raise unless the context user may change the company's name and details: an Admin, the
-- sales lead, or (details only, and a prospect's name) a rep who reaches it through sales.
create function app.company_require(p_id uuid, p_what text) returns app.companies
language plpgsql stable security definer
set search_path = app, pg_temp
as $$
declare
    v app.companies;
begin
    select * into v from app.companies c where c.id = p_id and c.studio_id = app.sales_studio_id();
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    if app.current_user_has_studio_cap('users.manage') or app.sales_sees_all() then
        return v;
    end if;
    if app.sales_has_cap('sales.use') and app.company_visible_to_sales(p_id)
       and (p_what <> 'name' or v.client_since is null) then
        return v;
    end if;
    raise exception 'company_not_found' using errcode = '42501';
end
$$;

-- A new company. `p_as_client`: the studio side making one for a project (project.create);
-- it is a client from the start and its name must be free among clients (name_taken, 23505).
-- Otherwise a prospect, by someone in sales or an import; it may share any name.
create function app.company_create(
    p_name text, p_website text, p_location text, p_country text, p_as_client boolean,
    p_at timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_name text := btrim(coalesce(p_name, ''));
    v_id uuid;
begin
    if v_studio is null then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    if v_name = '' then
        raise exception 'invalid_name' using errcode = '22023';
    end if;
    if p_as_client then
        if app.current_side() is distinct from 'studio'
           or not app.current_user_has_studio_cap('project.create') then
            raise exception 'company_not_allowed' using errcode = '42501';
        end if;
        if exists (select 1 from app.companies c
                   where c.studio_id = v_studio and c.client_since is not null
                     and lower(c.name) = lower(v_name)) then
            raise exception 'name_taken' using errcode = '23505';
        end if;
    elsif not (app.sales_has_cap('sales.use') or app.sales_sees_all() or app.sales_import_access()) then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    insert into app.companies (studio_id, name, website, location, country, client_since,
                               created_at, updated_at)
    values (v_studio, v_name, nullif(btrim(p_website), ''), nullif(btrim(p_location), ''),
            nullif(btrim(p_country), '')::char(2), case when p_as_client then p_at end, p_at, p_at)
    returning id into v_id;
    if not p_as_client then
        insert into app.company_sales (company_id, studio_id, added_by, created_at, updated_at)
        values (v_id, v_studio, app.current_user_id(), p_at, p_at);
    end if;
    return v_id;
end
$$;

create function app.company_rename(p_id uuid, p_name text, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v app.companies := app.company_require(p_id, 'name');
    v_name text := btrim(coalesce(p_name, ''));
begin
    if v_name = '' then
        raise exception 'invalid_name' using errcode = '22023';
    end if;
    if v.client_since is not null and exists (
        select 1 from app.companies c
        where c.studio_id = v.studio_id and c.client_since is not null and c.id <> p_id
          and lower(c.name) = lower(v_name)) then
        raise exception 'name_taken' using errcode = '23505';
    end if;
    update app.companies set name = v_name, updated_at = p_at where id = p_id;
end
$$;

create function app.company_details(
    p_id uuid, p_website text, p_location text, p_country text, p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    perform app.company_require(p_id, 'details');
    update app.companies
    set website = nullif(btrim(p_website), ''), location = nullif(btrim(p_location), ''),
        country = nullif(btrim(p_country), '')::char(2), updated_at = p_at
    where id = p_id;
end
$$;

-- The sales part: the sales lead, Admins, or a rep with a person there. Made when missing.
create function app.company_sales_set(
    p_id uuid, p_segment text, p_sub_segment text, p_notes text, p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
begin
    select c.studio_id into v_studio from app.companies c
    where c.id = p_id and c.studio_id = app.sales_studio_id();
    if not found or not (app.sales_sees_all()
                         or (app.sales_has_cap('sales.use') and app.company_visible_to_sales(p_id))) then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    insert into app.company_sales (company_id, studio_id, segment, sub_segment, notes,
                                   created_at, updated_at)
    values (p_id, v_studio, nullif(btrim(p_segment), ''), nullif(btrim(p_sub_segment), ''),
            nullif(btrim(p_notes), ''), p_at, p_at)
    on conflict (company_id) do update
    set segment = excluded.segment, sub_segment = excluded.sub_segment, notes = excluded.notes,
        updated_at = excluded.updated_at;
end
$$;

-- Become a client (once): onboarding, a new project, a project moved to it. name_taken (23505)
-- when another client has the name. True when it was a prospect until now.
create function app.company_mark_client(p_id uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v app.companies;
begin
    select * into v from app.companies c where c.id = p_id and c.studio_id = app.sales_studio_id()
    for update;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    if not ((app.current_side() = 'studio' and app.current_user_has_studio_cap('project.create')
             and (v.client_since is not null or app.company_visible_to_sales(p_id)))
            or (app.sales_has_cap('sales.use') and app.company_visible_to_sales(p_id))) then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    if v.client_since is not null then
        return false;
    end if;
    if exists (select 1 from app.companies c
               where c.studio_id = v.studio_id and c.client_since is not null and c.id <> p_id
                 and lower(c.name) = lower(v.name)) then
        raise exception 'name_taken' using errcode = '23505';
    end if;
    update app.companies set client_since = p_at, updated_at = p_at where id = p_id;
    return true;
end
$$;

-- A company's projects as sales sees them: name, stage and delivery date only, for someone
-- who reaches the company through sales (reps have no project rights). The stage is the
-- studio's in short: delivered, in production (a plan confirmed once), or setting up.
create function app.company_projects(p_id uuid)
returns table (project_id uuid, name text, delivery_on date, state text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.id, p.name,
           (select coalesce(m.agreed_date, m.planned_end) from app.milestones m
            where m.project_id = p.id and m.kind = 'delivery'
            order by m.position desc limit 1),
           case
               when exists (select 1 from app.milestones m where m.project_id = p.id
                              and m.kind = 'delivery' and m.status = 'done')
                    and exists (select 1 from app.milestones m where m.project_id = p.id
                                  and m.agreed_date is not null)
                   then 'delivered'
               when exists (select 1 from app.milestones m where m.project_id = p.id
                              and m.agreed_date is not null)
                   then 'in_production'
               else 'setting_up'
           end
    from app.projects p
    where p.client_company_id = p_id
      and p.studio_id = app.sales_studio_id()
      and (app.sales_sees_all()
           or (app.sales_has_cap('sales.use') and app.company_visible_to_sales(p_id)))
    order by p.created_at desc, p.id
$$;

-- Merge `p_remove` into `p_keep`: people, import rows, projects and sign-in people move; keep's
-- name stays; its empty details and sales facts are filled from remove's; one audit entry and
-- one history line on each moved person; remove is gone. For Admins and the sales lead, and
-- for a rep onboarding their prospect into the client of the same name. Returns the people moved.
create function app.company_merge(p_keep uuid, p_remove uuid, p_at timestamptz) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_keep app.companies;
    v_remove app.companies;
    v_people uuid[];
    v_projects int;
    v_sign_in int;
    v_since timestamptz;
    v_uid uuid;
    v_plain boolean;
begin
    if v_studio is null or p_keep = p_remove then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    -- The same order as every other taker of these locks: two merges cannot deadlock.
    perform pg_advisory_xact_lock(hashtextextended('company:' || least(p_keep, p_remove)::text, 0));
    perform pg_advisory_xact_lock(hashtextextended('company:' || greatest(p_keep, p_remove)::text, 0));
    perform 1 from app.companies c where c.id in (p_keep, p_remove) order by c.id for update;
    select * into v_keep from app.companies c where c.id = p_keep and c.studio_id = v_studio;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    select * into v_remove from app.companies c where c.id = p_remove and c.studio_id = v_studio;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    -- Who may: an Admin always. The sales lead, and a rep onboarding their prospect into the
    -- client of the same name, only when the one removed is a prospect with no project and no
    -- sign-in person: moving a client's sign-in people shows them another company's work.
    v_plain := v_remove.client_since is null
        and not exists (select 1 from app.projects p where p.client_company_id = p_remove)
        and not exists (select 1 from app.client_users u where u.client_company_id = p_remove);
    if not (app.current_user_has_studio_cap('users.manage')
            or (app.sales_sees_all() and v_plain)
            or (app.sales_has_cap('sales.use') and v_plain
                and v_keep.client_since is not null
                and app.company_visible_to_sales(p_remove)
                and lower(btrim(v_keep.name)) = lower(btrim(v_remove.name)))) then
        raise exception 'company_not_found' using errcode = '42501';
    end if;

    -- Remove's name must not collide when keep becomes a client through it.
    v_since := case when v_keep.client_since is null then v_remove.client_since
                    when v_remove.client_since is null then v_keep.client_since
                    else least(v_keep.client_since, v_remove.client_since) end;
    if v_keep.client_since is null and v_since is not null and exists (
        select 1 from app.companies c
        where c.studio_id = v_studio and c.client_since is not null
          and c.id not in (p_keep, p_remove) and lower(c.name) = lower(v_keep.name)) then
        raise exception 'name_taken' using errcode = '23505';
    end if;

    with moved as (
        update app.sales_people set company_id = p_keep, updated_at = p_at
        where company_id = p_remove returning id)
    select coalesce(array_agg(id), '{}') into v_people from moved;
    update app.sales_import_companies ic set company_id = p_keep
    where ic.company_id = p_remove
      and not exists (select 1 from app.sales_import_companies k
                      where k.company_id = p_keep and k.job_id = ic.job_id);
    delete from app.sales_import_companies where company_id = p_remove;
    -- The same company under one id: a project whose company is fixed (work started) moves
    -- too. app.projects_company_guard stops a person changing it, so this one statement runs
    -- with no person in the context.
    v_uid := app.current_user_id();
    perform set_config('app.user_id', '', true);
    update app.projects set client_company_id = p_keep where client_company_id = p_remove;
    get diagnostics v_projects = row_count;
    perform set_config('app.user_id', coalesce(v_uid::text, ''), true);
    update app.client_users set client_company_id = p_keep where client_company_id = p_remove;
    get diagnostics v_sign_in = row_count;

    -- The sales facts: keep's, empty ones filled from remove's.
    if exists (select 1 from app.company_sales s where s.company_id = p_remove) then
        if exists (select 1 from app.company_sales s where s.company_id = p_keep) then
            update app.company_sales k
            set segment = coalesce(nullif(btrim(k.segment), ''), r.segment),
                sub_segment = coalesce(nullif(btrim(k.sub_segment), ''), r.sub_segment),
                notes = coalesce(nullif(btrim(k.notes), ''), r.notes),
                added_by = coalesce(k.added_by, r.added_by),
                updated_at = p_at
            from app.company_sales r
            where k.company_id = p_keep and r.company_id = p_remove;
        else
            insert into app.company_sales (company_id, studio_id, segment, sub_segment, notes,
                                           twenty_id, added_by, created_at, updated_at)
            select p_keep, studio_id, segment, sub_segment, notes, null, added_by, created_at, p_at
            from app.company_sales where company_id = p_remove;
        end if;
    end if;

    update app.companies k
    set website = coalesce(nullif(btrim(k.website), ''), v_remove.website),
        location = coalesce(nullif(btrim(k.location), ''), v_remove.location),
        country = coalesce(k.country, v_remove.country),
        client_since = v_since,
        updated_at = p_at
    where k.id = p_keep;

    insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data)
    select v_studio, x.id, p_at, app.current_user_id(), 'change',
           format('Company merged into %s (was %s)', v_keep.name, v_remove.name),
           jsonb_build_object('field', 'company',
                              'from', jsonb_build_object('id', p_remove, 'name', v_remove.name),
                              'to', jsonb_build_object('id', p_keep, 'name', v_keep.name),
                              'merged', true)
    from unnest(v_people) as x(id);

    insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (v_studio, app.current_user_id(), 'company.merged', 'company', p_keep,
            jsonb_build_object('removed', p_remove, 'removed_name', v_remove.name,
                               'kept_name', v_keep.name, 'people', cardinality(v_people),
                               'projects', v_projects, 'sign_in_people', v_sign_in),
            p_at);

    -- No Twenty id is lost: remove's (and those merged into it before) stay with keep, as its
    -- own when keep had none, else among the merged ones the copy also matches on.
    update app.company_sales k
    set merged_twenty_ids = k.merged_twenty_ids || r.merged_twenty_ids
        || case when r.twenty_id is not null and k.twenty_id is not null
                then array[r.twenty_id] else '{}'::text[] end
    from app.company_sales r
    where k.company_id = p_keep and r.company_id = p_remove;
    if (select twenty_id from app.company_sales where company_id = p_keep) is null then
        with r as (
            update app.company_sales set twenty_id = null
            where company_id = p_remove and twenty_id is not null returning twenty_id)
        update app.company_sales k set twenty_id = r.twenty_id from r where k.company_id = p_keep;
    end if;
    delete from app.companies where id = p_remove;
    return cardinality(v_people);
end
$$;

-- Companies that look like the same one (the same name, ignoring letter case and spaces), for
-- the sales lead and Admins.
create function app.company_duplicates() returns table (name_key text, ids uuid[])
language sql stable security definer
set search_path = app, pg_temp
as $$
    select k, array_agg(id order by client_since nulls last, created_at, id)
    from (select c.id, c.client_since, c.created_at,
                 lower(regexp_replace(btrim(c.name), '\s+', ' ', 'g')) as k
          from app.companies c
          where c.studio_id = app.sales_studio_id()) x
    where app.sales_sees_all() or app.current_user_has_studio_cap('users.manage')
    group by k
    having count(*) > 1
    order by k
$$;

-- The company a person in sales means by a name: a client of that name first, then the oldest
-- prospect. Any company may be named (15 Dec: leads at one company go to different reps).
create function app.sales_company_find(p_name text) returns uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.id
    from app.companies c
    where app.sales_has_cap('sales.use')
      and c.studio_id = app.sales_studio_id()
      and lower(btrim(c.name)) = lower(btrim(p_name))
    order by c.client_since is null, c.created_at, c.id
    limit 1
$$;

-- The other people at a company the caller works, as names only: name, job title and their
-- rep's name. Nothing for someone who does not reach the company through a person of theirs.
create function app.sales_company_colleagues(p_company uuid)
returns table (name text, job_title text, rep_name text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.name, p.job_title, u.display_name
    from app.sales_people p
    left join app.users u on u.id = p.owner_id
    where p.company_id = p_company
      and p.studio_id = app.sales_studio_id()
      and app.sales_has_cap('sales.use')
      and p_company in (select app.sales_visible_company_ids())
      and not (p.owner_id is not null and p.owner_id in (select app.sales_visible_owner_ids()))
      and p.id not in (select app.sales_extra_person_ids())
    order by lower(p.name), p.id
$$;

-- An import's company: filled where empty, or made (a prospect).
create function app.company_import_fill(
    p_id uuid, p_website text, p_location text, p_segment text, p_sub_segment text,
    p_at timestamptz
) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
begin
    if v_studio is null or not app.sales_import_access() then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    update app.companies
    set website = coalesce(nullif(btrim(website), ''), p_website, website),
        location = coalesce(nullif(btrim(location), ''), p_location, location),
        updated_at = p_at
    where id = p_id and studio_id = v_studio;
    if not found then
        raise exception 'company_not_found' using errcode = '42501';
    end if;
    insert into app.company_sales (company_id, studio_id, segment, sub_segment, created_at, updated_at)
    values (p_id, v_studio, p_segment, p_sub_segment, p_at, p_at)
    on conflict (company_id) do update
    set segment = coalesce(nullif(btrim(company_sales.segment), ''), excluded.segment, company_sales.segment),
        sub_segment = coalesce(nullif(btrim(company_sales.sub_segment), ''), excluded.sub_segment,
                               company_sales.sub_segment),
        updated_at = p_at;
end
$$;

create function app.company_import_create(
    p_name text, p_website text, p_location text, p_country text, p_segment text,
    p_sub_segment text, p_at timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_id uuid;
begin
    if v_studio is null or not app.sales_import_access() then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    insert into app.companies (studio_id, name, website, location, country, created_at, updated_at)
    values (v_studio, btrim(p_name), p_website, p_location, p_country::char(2), p_at, p_at)
    returning id into v_id;
    insert into app.company_sales (company_id, studio_id, segment, sub_segment, created_at, updated_at)
    values (v_id, v_studio, p_segment, p_sub_segment, p_at, p_at);
    return v_id;
end
$$;

-- An import's undo: the prospects it made that are left with nobody, no project and no
-- sign-in person go. Returns how many.
create function app.company_delete_unused(p_ids uuid[]) returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_n int;
begin
    if app.sales_studio_id() is null or not app.sales_import_access() then
        raise exception 'company_not_allowed' using errcode = '42501';
    end if;
    delete from app.companies c
    where c.id = any (p_ids) and c.studio_id = app.sales_studio_id() and c.client_since is null
      and not exists (select 1 from app.sales_people p where p.company_id = c.id)
      and not exists (select 1 from app.projects p where p.client_company_id = c.id)
      and not exists (select 1 from app.client_users u where u.client_company_id = c.id);
    get diagnostics v_n = row_count;
    return v_n;
end
$$;

------------------------------------------------------------------------------------------
-- 7. Onboarding marks the same company a client
------------------------------------------------------------------------------------------
drop function app.sales_onboard_project(uuid, uuid, uuid, text, text, text, text, timestamptz);
create function app.sales_onboard_project(
    p_company uuid, p_project uuid, p_code text, p_name text,
    p_notice_title text, p_notice_body text, p_now timestamptz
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
    if not exists (select 1 from app.companies c where c.id = p_company and c.studio_id = v_studio)
       or not app.company_visible_to_sales(p_company) then
        raise exception 'sales_not_found' using errcode = '42501';
    end if;
    insert into app.projects (id, studio_id, client_company_id, code, name, round_limit,
                              feedback_send_mode, created_at, updated_at)
    values (p_project, v_studio, p_company, p_code, p_name, 3, 'any_member', p_now, p_now)
    on conflict do nothing;
    get diagnostics v_rows = row_count;
    if v_rows = 0 then
        return false;
    end if;
    perform app.company_mark_client(p_company, p_now);
    insert into app.notifications (studio_id, user_id, event, category, project_id, title, body,
                                   target, created_at)
    select v_studio, u.id, 'sales_onboarded', 'my_work', p_project, p_notice_title,
           coalesce(p_notice_body, ''), '/projects/' || p_project::text, p_now
    from app.users u
    join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
    join app.roles r on r.id = m.role_id and r.project_scope = 'all'
    where u.studio_id = v_studio and u.status = 'active' and u.side = 'studio'
      and u.id <> v_user
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = m.role_id and rc.studio_id = m.studio_id
                    and rc.cap_key = 'project.create')
      and (not m.is_freelancer or m.access_ends_on >= (p_now at time zone 'Asia/Kolkata')::date);
    return true;
end
$$;

------------------------------------------------------------------------------------------
-- 8. Grants
------------------------------------------------------------------------------------------
revoke all on function app.sales_visible_company_ids() from public;
revoke all on function app.company_visible_to_sales(uuid) from public;
revoke all on function app.company_require(uuid, text) from public;
revoke all on function app.company_create(text, text, text, text, boolean, timestamptz) from public;
revoke all on function app.company_rename(uuid, text, timestamptz) from public;
revoke all on function app.company_details(uuid, text, text, text, timestamptz) from public;
revoke all on function app.company_sales_set(uuid, text, text, text, timestamptz) from public;
revoke all on function app.company_mark_client(uuid, timestamptz) from public;
revoke all on function app.company_projects(uuid) from public;
revoke all on function app.company_merge(uuid, uuid, timestamptz) from public;
revoke all on function app.company_duplicates() from public;
revoke all on function app.sales_company_find(text) from public;
revoke all on function app.sales_company_colleagues(uuid) from public;
revoke all on function app.company_import_fill(uuid, text, text, text, text, timestamptz) from public;
revoke all on function app.company_import_create(text, text, text, text, text, text, timestamptz) from public;
revoke all on function app.company_delete_unused(uuid[]) from public;
revoke all on function app.sales_onboard_project(uuid, uuid, text, text, text, text, timestamptz) from public;

grant execute on function app.sales_visible_company_ids() to xp_app;
grant execute on function app.company_visible_to_sales(uuid) to xp_app;
grant execute on function app.company_create(text, text, text, text, boolean, timestamptz) to xp_app;
grant execute on function app.company_rename(uuid, text, timestamptz) to xp_app;
grant execute on function app.company_details(uuid, text, text, text, timestamptz) to xp_app;
grant execute on function app.company_sales_set(uuid, text, text, text, timestamptz) to xp_app;
grant execute on function app.company_mark_client(uuid, timestamptz) to xp_app;
grant execute on function app.company_projects(uuid) to xp_app;
grant execute on function app.company_merge(uuid, uuid, timestamptz) to xp_app;
grant execute on function app.company_duplicates() to xp_app;
grant execute on function app.sales_company_find(text) to xp_app;
grant execute on function app.sales_company_colleagues(uuid) to xp_app;
grant execute on function app.company_import_fill(uuid, text, text, text, text, timestamptz) to xp_app;
grant execute on function app.company_import_create(text, text, text, text, text, text, timestamptz) to xp_app;
grant execute on function app.company_delete_unused(uuid[]) to xp_app;
grant execute on function app.sales_onboard_project(uuid, uuid, text, text, text, text, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 9. Readers that named the old tables
------------------------------------------------------------------------------------------

-- Names that hold a person's name stay readable: company names come from the one record.
create or replace function app.privacy_rules(p_user uuid) returns app.privacy_rules_t
language plpgsql stable
set search_path = app, pg_temp
as $$
declare
    r app.privacy_rules_t;
    v_studio uuid;
    v_name text;
    v_email text;
    v_phone text;
    v_side text;
    v_digits text;
    v_sep constant text := '[ .()' || chr(160) || '-]{0,2}';
    v_w constant text := app.privacy_word_chars();
    v_probes text[] := '{}';
    v_run text;
    v_form text;
    v_alts text[];
    v_cc text;
    k integer;
begin
    select u.studio_id, btrim(u.display_name), u.email::text, u.phone, u.side
    into v_studio, v_name, v_email, v_phone, v_side
    from app.users u where u.id = p_user;
    r.contacts := '{}';
    r.names := '{}';
    r.keep := '{}';
    r.anon := case when v_side = 'client' then 'Former client member' else 'Former studio member' end;

    if v_email is not null then
        foreach v_form in array array[v_email, app.privacy_html(v_email)] loop
            r.contacts := r.contacts
                || ('(?<![0-9A-Za-z._%+''@-])' || app.privacy_rx_literal(v_form)
                    || '(?![0-9A-Za-z_@-]|\.[0-9A-Za-z])');
        end loop;
        v_probes := v_probes || app.privacy_rx_literal(split_part(v_email, '@', 2));
    end if;
    v_digits := regexp_replace(coalesce(v_phone, ''), '\D', '', 'g');
    if char_length(v_digits) >= 7 then
        -- As written with the country code (with or without its "+" and spacing), and in the
        -- national forms: without 1 to 3 leading digits (the country code) and, where it is
        -- written, with a leading 0 ("415-555-0123", "(415) 555-0123", "098123 45678").
        v_alts := array['\+?' || regexp_replace(v_digits, '(\d)(?=\d)', '\1' || v_sep, 'g')];
        for k in 1 .. 3 loop
            exit when char_length(v_digits) - k < 7;
            v_cc := regexp_replace(left(v_digits, k), '(\d)(?=\d)', '\1' || v_sep, 'g');
            v_alts := v_alts
                || ('(?:\+?' || v_cc || v_sep || '|0)?'
                    || regexp_replace(substr(v_digits, k + 1), '(\d)(?=\d)', '\1' || v_sep, 'g'));
        end loop;
        r.contacts := r.contacts
            || ('(?<![0-9A-Za-z_])(?:' || array_to_string(v_alts, '|') || ')(?![0-9A-Za-z_])');
        v_probes := v_probes || regexp_replace(right(v_digits, 7), '(\d)(?=\d)', '\1' || v_sep, 'g');
    end if;

    if v_name is not null and v_name <> r.anon then
        -- Whatever the letter case: "RAM" and "ram" go with "Ram", never "program" (the word
        -- boundaries below).
        r.name_flags := 'gi';
        foreach v_form in array array[v_name, app.privacy_html(v_name)] loop
            r.names := r.names
                || ('(?<![' || v_w || '])(?<![' || v_w || '][''' || chr(8217) || '])'
                    || '(?<![' || v_w || ']&#39;)' || app.privacy_rx_literal(v_form)
                    || '(?![' || v_w || '])');
        end loop;
        select coalesce(array_agg(distinct f), '{}') into r.keep
        from (select u.display_name as n from app.users u
              where u.studio_id = v_studio and u.id <> p_user
              union select p.name from app.projects p where p.studio_id = v_studio
              union select c.name from app.companies c where c.studio_id = v_studio
              union select m.name from app.milestones m where m.studio_id = v_studio) k
        cross join lateral (values (k.n), (app.privacy_html(k.n))) as forms (f)
        where char_length(k.n) > char_length(v_name)
          and strpos(lower(k.n), lower(v_name)) > 0;
        -- A cheap test for rows that cannot hold the name, whatever its script: its longest
        -- word (without the characters HTML writes differently), in lower case.
        select lower(w) into r.name_probe
        from regexp_split_to_table(v_name, '\s+') w
        where w !~ '[&<>"'']'
        order by char_length(w) desc, w limit 1;
        -- The longest plain run of the name: cheap to look for in the stored JSON, however the
        -- rest of the name is escaped there. A name without one is looked for by that word
        -- (a name in another script, say), and only a name with neither everywhere.
        select m[1] into v_run
        from regexp_matches(v_name, '[0-9A-Za-z]+', 'g') m
        order by char_length(m[1]) desc limit 1;
        v_probes := v_probes || coalesce(v_run, app.privacy_rx_literal(r.name_probe), '');
    end if;
    r.probe := case when cardinality(v_probes) = 0 then null
                    when '' = any(v_probes) then '.'
                    else '(' || array_to_string(v_probes, '|') || ')' end;
    return r;
end
$$;

-- A company of that name exists (any, prospect or client).
create or replace function app.sales_company_taken(p_name text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.use')
       and exists (select 1 from app.companies c
                   where c.studio_id = app.sales_studio_id()
                     and lower(c.name) = lower(p_name))
$$;

-- Claiming an unknown caller takes the person only (15 Dec: people, not companies).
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
    update app.sales_people set owner_id = v_me, updated_at = p_now where id = p_person;
    v_moved := array[p_person];
    return jsonb_build_object('result', 'claimed', 'moved', to_jsonb(v_moved));
end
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
      and (p_after is null or (w.since, p.id) > (p_after, p_after_id))
    order by w.since, p.id
    limit least(greatest(coalesce(p_limit, 50), 1), 100)
$$;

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
                   when 'segment' then coalesce(cs.segment, '')
                   when 'country' then coalesce(p.country::text, co.country::text, '')
                   else date_trunc('week', c.d::timestamp)::date::text
               end as k
        from calls c
        left join app.sales_people p on p.id = c.person_id
        left join app.companies co on co.id = p.company_id
        left join app.company_sales cs on cs.company_id = p.company_id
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
               cs.segment, co.country as ccountry,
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

create or replace function app.sales_people_search_ids(p_like text, p_digits text) returns setof uuid
language sql stable security definer rows 200
set search_path = app, pg_temp
as $$
    select p.id
    from (
        select id from app.sales_people where lower(name) like p_like escape '\'
        union
        select id from app.sales_people where lower(email::text) like p_like escape '\'
        union
        select p2.id from app.sales_people p2
        join app.companies c2 on c2.id = p2.company_id
        where lower(c2.name) like p_like escape '\'
        union
        select person_id from app.sales_phones
        where p_digits is not null and e164 like '%' || p_digits || '%'
    ) m
    join app.sales_people p on p.id = m.id
    where p.studio_id = (select app.sales_studio_id())
      and (select app.sales_has_cap('sales.use'))
      and ((select app.sales_sees_all())
           or p.owner_id in (select app.sales_visible_owner_ids())
           or p.id in (select app.sales_extra_person_ids()))
$$;
