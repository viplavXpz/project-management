-- Sales CRM, Wave 0 Task 1 (contract C1): sales access as a second grant beside the studio role.
--
-- 1. app.roles gains `area` ('studio' | 'sales'). Built-in keys gain sales_rep and sales_lead:
--    side 'studio', project scope 'all', area 'sales'. A sales-area role never reaches a project
--    (it can never sit in studio_memberships, so app.visible_project_ids() never sees it).
-- 2. app.sales_grants: at most one sales role per user, beside (or instead of) the studio role.
-- 3. Triggers keep studio memberships on studio-area roles and sales grants on sales-area roles.
-- 4. Every Admin built-in role holds the eight sales capabilities (its set is fixed, R17).
-- 5. RLS helpers: app.sales_has_cap(text), app.sales_sees_all(), app.sales_visible_owner_ids().
--    A capability counts when the studio role OR the sales grant holds it.

------------------------------------------------------------------------------------------
-- 1. Roles
------------------------------------------------------------------------------------------
alter table app.roles add column area text not null default 'studio'
    check (area in ('studio', 'sales'));

alter table app.roles drop constraint roles_builtin_key_check;
alter table app.roles add constraint roles_builtin_key_check check (builtin_key in
    ('admin', 'lead', 'artist', 'freelancer', 'client_lead', 'client_reviewer',
     'sales_rep', 'sales_lead'));
-- A sales role is a studio-side, all-reaching role (it never reaches projects: see 3.).
alter table app.roles add constraint roles_sales_area_shape check (
    area = 'studio' or (side = 'studio' and project_scope = 'all'));
-- The two sales built-ins are sales-area roles, and every other built-in is a studio one.
alter table app.roles add constraint roles_builtin_area check (
    builtin_key is null or (area = 'sales') = (builtin_key in ('sales_rep', 'sales_lead')));

-- xp_app reads the column (table-level select); it has no insert or update grant on it, so
-- custom roles stay studio-area.

------------------------------------------------------------------------------------------
-- 2. Sales grants
------------------------------------------------------------------------------------------
create table app.sales_grants (
    user_id    uuid primary key,
    studio_id  uuid not null references app.studios (id),
    role_id    uuid not null,
    created_at timestamptz not null default now(),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade,
    foreign key (role_id, studio_id) references app.roles (id, studio_id)
);
create index sales_grants_role_idx on app.sales_grants (role_id);

alter table app.sales_grants enable row level security;
alter table app.sales_grants force row level security;
create policy owner_all on app.sales_grants as permissive for all to xp_migrator
    using (true) with check (true);
grant select, insert, update (role_id), delete on app.sales_grants to xp_app;

------------------------------------------------------------------------------------------
-- 3. Area guards (invoker trigger functions; the reads go through a definer helper so the
--    caller's RLS view of roles cannot hide the row).
------------------------------------------------------------------------------------------
create function app.sales_role_area(p_role_id uuid) returns text
language sql stable security definer
set search_path = app, pg_temp
as $$
    select r.area from app.roles r where r.id = p_role_id
$$;

create function app.memberships_guard_area() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if app.sales_role_area(new.role_id) is distinct from 'studio' then
        raise exception 'a studio membership needs a studio role' using errcode = '23514';
    end if;
    return new;
end
$$;
create trigger memberships_guard_area
    before insert or update of role_id on app.studio_memberships
    for each row execute function app.memberships_guard_area();

create function app.sales_grants_guard() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if app.sales_role_area(new.role_id) is distinct from 'sales' then
        raise exception 'a sales grant needs a sales role' using errcode = '23514';
    end if;
    if not exists (select 1 from app.users u where u.id = new.user_id and u.side = 'studio') then
        raise exception 'a sales grant is for studio-side users' using errcode = '23514';
    end if;
    return new;
end
$$;
create trigger sales_grants_guard
    before insert or update on app.sales_grants
    for each row execute function app.sales_grants_guard();

-- Project members never carry a sales role either.
create function app.project_members_guard_area() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if app.sales_role_area(new.role_id) = 'sales' then
        raise exception 'a project member cannot hold a sales role' using errcode = '23514';
    end if;
    return new;
end
$$;
create trigger project_members_guard_area
    before insert or update of role_id on app.project_members
    for each row execute function app.project_members_guard_area();

------------------------------------------------------------------------------------------
-- 4. Seed: the two sales built-ins for every studio, and the eight caps on every Admin.
--    (New studios: db::roles::seed_builtin_roles.)
------------------------------------------------------------------------------------------
insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key, area)
select s.id, 'studio', v.name, 'all', true, v.key, 'sales'
from app.studios s
cross join (values ('sales_rep', 'Sales rep'), ('sales_lead', 'Sales lead')) as v (key, name)
on conflict (studio_id, builtin_key) do nothing;

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'sales.use'
from app.roles r where r.builtin_key = 'sales_rep'
on conflict (role_id, cap_key) do nothing;

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, k
from app.roles r
cross join unnest(array['sales.use', 'sales.see_all', 'sales.assign', 'sales.import',
                        'sales.settings', 'sales.numbers', 'sales.recordings_all',
                        'sales.calling_admin']) as k
where r.builtin_key in ('sales_lead', 'admin')
on conflict (role_id, cap_key) do nothing;

------------------------------------------------------------------------------------------
-- 5. RLS helpers
------------------------------------------------------------------------------------------
-- Whether the context user (active, studio side) holds `p_cap` through the studio role or the
-- sales grant. A freelancer's studio role counts only while their access lasts; the date is the
-- caller's (statement start), as in app.current_user_has_studio_cap.
create function app.sales_has_cap(p_cap text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id
        where u.id = app.current_user_id()
          and u.status = 'active'
          and u.side = 'studio'
          and rc.cap_key = p_cap
          and (not m.is_freelancer
               or m.access_ends_on >= (now() at time zone 'Asia/Kolkata')::date)
    ) or exists (
        select 1
        from app.users u
        join app.sales_grants g on g.user_id = u.id and g.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = g.role_id and rc.studio_id = g.studio_id
        where u.id = app.current_user_id()
          and u.status = 'active'
          and u.side = 'studio'
          and rc.cap_key = p_cap
    )
$$;

-- May the context user give or take the sales role p_role: users.manage, and every capability
-- of the role held themself (through either grant).
create function app.sales_may_grant(p_role uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('users.manage')
       and not exists (select 1 from app.role_capabilities rc
                       where rc.role_id = p_role and not app.sales_has_cap(rc.cap_key))
$$;

-- The context user sees every sales record of their studio.
create function app.sales_sees_all() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.sales_has_cap('sales.see_all')
$$;

-- Owners whose records the context user sees as their own: their own id, when they use sales.
create function app.sales_visible_owner_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_id() where app.sales_has_cap('sales.use')
$$;

-- Per-studio sales seed, called by db::roles::seed_builtin_roles for a new studio. Empty here;
-- 0052 gives it the status list.
create function app.sales_seed_studio(p_studio uuid) returns void
language sql volatile
set search_path = app, pg_temp
as $$
    select
$$;

revoke all on function app.sales_seed_studio(uuid) from public;
grant execute on function app.sales_seed_studio(uuid) to xp_app;
revoke all on function app.sales_role_area(uuid) from public;
revoke all on function app.memberships_guard_area() from public;
revoke all on function app.sales_grants_guard() from public;
revoke all on function app.project_members_guard_area() from public;
revoke all on function app.sales_has_cap(text) from public;
revoke all on function app.sales_may_grant(uuid) from public;
grant execute on function app.sales_may_grant(uuid) to xp_app;
revoke all on function app.sales_sees_all() from public;
revoke all on function app.sales_visible_owner_ids() from public;
grant execute on function app.sales_role_area(uuid) to xp_app;
grant execute on function app.memberships_guard_area() to xp_app;
grant execute on function app.sales_grants_guard() to xp_app;
grant execute on function app.project_members_guard_area() to xp_app;
grant execute on function app.sales_has_cap(text) to xp_app;
grant execute on function app.sales_sees_all() to xp_app;
grant execute on function app.sales_visible_owner_ids() to xp_app;

-- The sales_grants policies (here: they call app.sales_may_grant above).
-- Visible within the studio; written by someone who holds users.manage AND every capability of
-- the sales role being given or taken (never more than they hold themself, like role grants).
create policy app_select on app.sales_grants as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id()));
create policy app_write on app.sales_grants as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.sales_may_grant(role_id)))
    with check (studio_id = (select app.current_studio_id())
                and (select app.sales_may_grant(role_id)));
