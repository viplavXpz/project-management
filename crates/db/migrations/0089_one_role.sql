-- One role per person (owner decision, 10 Dec 2026: "One role each, and call Lead a Lead Artist
-- so Sales lead does not get confused").
--
-- 1. A person holds exactly one role: a studio membership OR a sales grant, never both. The
--    database refuses the second one (triggers on both tables, 23514).
-- 2. "Takes leads": an Admin may take leads (app.sales_takes_leads). Only an active person whose
--    studio role is the built-in Admin can have it; it goes when they stop being Admin. Admins
--    who take leads are reps (app.sales_reps, is_lead = true: no fresh leads, no reshuffle).
-- 3. A studio membership can now be deleted by someone who holds users.manage (a studio role
--    changed for a sales role). What hung off it ends with it (QC requests it was checking).
-- 4. The data: every built-in Admin who owns sales people or companies, or holds a sales grant with
--    sales.use, takes leads; every Admin's sales grant goes. Anyone else holding both keeps the
--    sales grant and loses the studio role (assignments and project places go, as for a
--    deactivation). Nobody's lead changes owner.
-- 5. The built-in Lead role is called "Lead Artist" where it is still called "Lead".

------------------------------------------------------------------------------------------
-- 2. Takes leads
------------------------------------------------------------------------------------------
create table app.sales_takes_leads (
    user_id    uuid primary key,
    studio_id  uuid not null references app.studios (id),
    created_at timestamptz not null default now(),
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
create index sales_takes_leads_studio_idx on app.sales_takes_leads (studio_id);

alter table app.sales_takes_leads enable row level security;
alter table app.sales_takes_leads force row level security;
create policy owner_all on app.sales_takes_leads as permissive for all to xp_migrator
    using (true) with check (true);
-- Read within the sales context's studio; written by whoever holds sales.settings (the sales
-- lead, an Admin).
create policy app_select on app.sales_takes_leads as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id()));
create policy app_write on app.sales_takes_leads as permissive for all to xp_app
    using (studio_id = (select app.current_studio_id())
           and (select app.sales_has_cap('sales.settings')))
    with check (studio_id = (select app.current_studio_id())
                and (select app.sales_has_cap('sales.settings')));
grant select, insert, delete on app.sales_takes_leads to xp_app;

-- Only an active person whose studio role is the built-in Admin (definer: the caller's view of
-- memberships and roles cannot hide the row).
create function app.sales_takes_leads_guard() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if not exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        where u.id = new.user_id and u.studio_id = new.studio_id
          and u.status = 'active' and r.builtin_key = 'admin' and not m.is_freelancer
    ) then
        raise exception 'only an active Admin takes leads' using errcode = '23514';
    end if;
    return new;
end
$$;
create trigger sales_takes_leads_guard
    before insert or update on app.sales_takes_leads
    for each row execute function app.sales_takes_leads_guard();

-- An Admin who gets another studio role, or loses the studio role, no longer takes leads.
create function app.sales_takes_leads_follow_role() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if tg_op = 'DELETE' then
        delete from app.sales_takes_leads t where t.user_id = old.user_id;
        return null;
    end if;
    if not exists (select 1 from app.roles r
                   where r.id = new.role_id and r.builtin_key = 'admin') then
        delete from app.sales_takes_leads t where t.user_id = new.user_id;
    end if;
    return null;
end
$$;
create trigger studio_memberships_takes_leads
    after update of role_id or delete on app.studio_memberships
    for each row execute function app.sales_takes_leads_follow_role();

-- A change is an access change for that person, like a sales grant (their stream re-checks).
create trigger sales_takes_leads_live_ins after insert on app.sales_takes_leads
    referencing new table as new_rows
    for each statement execute function app.sales_grants_live_ins();
create trigger sales_takes_leads_live_del after delete on app.sales_takes_leads
    referencing old table as old_rows
    for each statement execute function app.sales_grants_live_del();

-- Whether p_user's role lets them hold leads: a sales grant with sales.use, or the built-in
-- Admin with Takes leads. (Status is not looked at: a deactivated rep still "holds" theirs.)
create function app.sales_holds_leads(p_user uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.sales_grants g
                   join app.role_capabilities rc on rc.role_id = g.role_id
                   where g.user_id = p_user and rc.cap_key = 'sales.use')
        or exists (select 1 from app.sales_takes_leads t
                   join app.studio_memberships m on m.user_id = t.user_id and m.studio_id = t.studio_id
                   join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                   where t.user_id = p_user and r.builtin_key = 'admin')
$$;

-- Whether p_user owns open sales people (not closed) of the context's studio while their role
-- cannot hold leads: a role change or Takes leads off that does this is refused
-- (`move_leads_first`). Only for someone who manages people or the sales settings, or about
-- oneself (asked after a change of one's own role, which may have taken those rights away).
create function app.sales_strands_leads(p_user uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select (p_user = app.current_user_id()
            or app.current_user_has_studio_cap('users.manage')
            or app.sales_has_cap('sales.settings'))
       and exists (select 1 from app.sales_people p
                   where p.owner_id = p_user and p.studio_id = app.current_studio_id()
                     and p.lane <> 'closed')
       and not app.sales_holds_leads(p_user)
$$;

-- The studio's reps: active users whose sales grant holds sales.use, and active Admins who take
-- leads (is_lead: like the sales lead, they get no fresh leads and are no reshuffle target).
create or replace function app.sales_reps(p_studio uuid)
returns table (user_id uuid, name text, email text, is_lead boolean, time_zone text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.display_name, u.email::text, x.is_lead,
           (select s.value ->> 'time_zone' from app.sales_rep_settings s
            where s.user_id = u.id and s.key = 'day.rep')
    from (
        select g.user_id,
               exists (select 1 from app.role_capabilities rc
                       where rc.role_id = g.role_id and rc.cap_key = 'sales.see_all') as is_lead
        from app.sales_grants g
        where g.studio_id = p_studio
          and exists (select 1 from app.role_capabilities rc
                      where rc.role_id = g.role_id and rc.cap_key = 'sales.use')
        union all
        select t.user_id, true
        from app.sales_takes_leads t
        join app.studio_memberships m on m.user_id = t.user_id and m.studio_id = t.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        where t.studio_id = p_studio and r.builtin_key = 'admin'
    ) x
    join app.users u on u.id = x.user_id and u.studio_id = p_studio
    where p_studio = app.sales_studio_id()
      and (app.sales_sees_all() or app.sales_has_cap('sales.use'))
      and u.status = 'active'
    order by u.display_name, u.id
$$;

------------------------------------------------------------------------------------------
-- 3. Deleting a studio membership (a studio role changed for a sales role)
------------------------------------------------------------------------------------------
grant delete on app.studio_memberships to xp_app;
create policy app_delete on app.studio_memberships as permissive for delete to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');
create policy app_cap_delete on app.studio_memberships as restrictive for delete to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_user_has_studio_cap('users.manage')));

-- A checker whose studio role is gone: their open QC requests go back to the asker (as for a
-- role change, app.qc_checker_left).
create function app.qc_membership_gone() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_at timestamptz := app.write_time();
    v_id uuid;
begin
    for v_id in select q.id from app.qc_requests q
                where q.checker_id = old.user_id and q.state = 'asked'
                  and not app.can_check(q.project_id, old.user_id,
                                        (v_at at time zone 'Asia/Kolkata')::date)
                order by q.project_id, q.id
    loop
        perform app.end_qc(v_id, 'withdrawn', 'checker_left', v_at);
    end loop;
    return null;
end
$$;
create trigger studio_memberships_qc_gone after delete on app.studio_memberships
    for each row execute function app.qc_membership_gone();

------------------------------------------------------------------------------------------
-- 4. The data
------------------------------------------------------------------------------------------
-- Who keeps the studio role: the built-in Admin (the owner's rule). The last-admin rule counts
-- "effective admins" (any role holding users.manage and roles.manage), so nothing guarantees a
-- built-in Admin: the studios that have an effective admin now are noted, and the step below
-- fails loudly if one of them would be left with none.
create temporary table one_role_admin_studios on commit drop as
select distinct m.studio_id
from app.studio_memberships m
join app.users u on u.id = m.user_id and u.studio_id = m.studio_id
where u.status = 'active' and not m.is_freelancer
  and exists (select 1 from app.role_capabilities c
              where c.role_id = m.role_id and c.cap_key = 'users.manage')
  and exists (select 1 from app.role_capabilities c
              where c.role_id = m.role_id and c.cap_key = 'roles.manage');

create temporary table one_role_keepers on commit drop as
select m.user_id, m.studio_id, true as builtin_admin
from app.studio_memberships m
join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
where r.builtin_key = 'admin';

-- 4a. Admins who sold take leads: they own sales people or companies, or their grant uses sales.
insert into app.sales_takes_leads (user_id, studio_id, created_at)
select k.user_id, k.studio_id, now()
from one_role_keepers k
join app.users u on u.id = k.user_id and u.studio_id = k.studio_id
join app.studio_memberships m on m.user_id = k.user_id and m.studio_id = k.studio_id
where k.builtin_admin and u.status = 'active' and not m.is_freelancer
  and (exists (select 1 from app.sales_people p where p.owner_id = k.user_id)
       or exists (select 1 from app.sales_companies c where c.owner_id = k.user_id)
       or exists (select 1 from app.sales_grants g
                  join app.role_capabilities rc on rc.role_id = g.role_id
                  where g.user_id = k.user_id and rc.cap_key = 'sales.use'))
on conflict (user_id) do nothing;

insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select t.studio_id, null, 'sales.takes_leads_changed', 'user', t.user_id,
       jsonb_build_object('on', true, 'reason', 'one_role'), now()
from app.sales_takes_leads t;

-- 4b. Their sales grants go (Admin holds every sales capability through the studio role).
insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select g.studio_id, null, 'sales.role_changed', 'user', g.user_id,
       jsonb_build_object('from', r.builtin_key, 'to', null, 'reason', 'one_role'), now()
from app.sales_grants g
join app.roles r on r.id = g.role_id
where g.user_id in (select k.user_id from one_role_keepers k);
delete from app.sales_grants g where g.user_id in (select k.user_id from one_role_keepers k);

-- 4c. Anyone else holding both keeps the sales role and loses the studio role. What hangs off
-- the studio role goes as for a deactivation: milestone, task and comment assignments, and their
-- places on assigned projects; QC requests they were checking go back (triggers). Their
-- sessions end, as for any role change.
create temporary table one_role_movers on commit drop as
select m.user_id, m.studio_id, m.role_id as studio_role, g.role_id as sales_role
from app.studio_memberships m
join app.sales_grants g on g.user_id = m.user_id and g.studio_id = m.studio_id;

select set_config('app.archived_ok', 'remove_access', true);

insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select a.studio_id, null, 'comment.unassigned', 'comment', a.comment_id,
       jsonb_build_object('project', a.project_id, 'user', a.assignee_id,
                          'before', jsonb_build_object('assignee', a.assignee_id),
                          'after', jsonb_build_object('assignee', null),
                          'reason', 'one_role'),
       now()
from app.comment_assignments a
where a.assignee_id in (select v.user_id from one_role_movers v);
delete from app.comment_assignments a where a.assignee_id in (select v.user_id from one_role_movers v);
delete from app.milestone_assignees a where a.user_id in (select v.user_id from one_role_movers v);
update app.tasks t set assignee_user_id = null
where t.assignee_user_id in (select v.user_id from one_role_movers v);
update app.project_members pm set status = 'removed'
where pm.user_id in (select v.user_id from one_role_movers v)
  and pm.role_id is null and pm.status = 'active';

insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at)
select v.studio_id, null, 'user.role_changed', 'user', v.user_id,
       jsonb_build_object(
           'before', jsonb_build_object('role_id', v.studio_role, 'role_name', sr.name),
           'after', jsonb_build_object('role_id', v.sales_role, 'role_name', gr.name),
           'reason', 'one_role'),
       now()
from one_role_movers v
join app.roles sr on sr.id = v.studio_role
join app.roles gr on gr.id = v.sales_role;
delete from app.studio_memberships m where m.user_id in (select v.user_id from one_role_movers v);
delete from app.sessions s
where s.user_id in (select v.user_id from one_role_movers v)
   or s.preview_target_id in (select v.user_id from one_role_movers v);

select set_config('app.archived_ok', '', true);

-- 4d. No studio that had someone to manage people and roles is left without one.
do $$
declare
    v_studio uuid;
begin
    select a.studio_id into v_studio
    from one_role_admin_studios a
    where not exists (
        select 1 from app.studio_memberships m
        join app.users u on u.id = m.user_id and u.studio_id = m.studio_id
        where m.studio_id = a.studio_id and u.status = 'active' and not m.is_freelancer
          and exists (select 1 from app.role_capabilities c
                      where c.role_id = m.role_id and c.cap_key = 'users.manage')
          and exists (select 1 from app.role_capabilities c
                      where c.role_id = m.role_id and c.cap_key = 'roles.manage'))
    limit 1;
    if found then
        raise exception 'one role per person would leave studio % with nobody who manages people and roles: give one of its people the built-in Admin role first, then run this again', v_studio;
    end if;
end
$$;

------------------------------------------------------------------------------------------
-- 1. One role per person, from here on
------------------------------------------------------------------------------------------
-- Definer: the other table is read whatever the caller's view of it, and the person's row is
-- locked so that two concurrent writes (a membership and a grant) cannot both pass.
create function app.one_role_guard() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    perform 1 from app.users u where u.id = new.user_id for no key update;
    if tg_table_name = 'studio_memberships' then
        if exists (select 1 from app.sales_grants g where g.user_id = new.user_id) then
            raise exception 'a person holds one role: this person has a sales role'
                using errcode = '23514';
        end if;
    elsif exists (select 1 from app.studio_memberships m where m.user_id = new.user_id) then
        raise exception 'a person holds one role: this person has a studio role'
            using errcode = '23514';
    end if;
    return new;
end
$$;
create trigger studio_memberships_one_role
    before insert or update of user_id on app.studio_memberships
    for each row execute function app.one_role_guard();
create trigger sales_grants_one_role
    before insert or update of user_id on app.sales_grants
    for each row execute function app.one_role_guard();

------------------------------------------------------------------------------------------
-- 5. Lead Artist
------------------------------------------------------------------------------------------
update app.roles r set name = 'Lead Artist'
where r.builtin_key = 'lead' and r.name = 'Lead'
  and not exists (select 1 from app.roles o
                  where o.studio_id = r.studio_id and o.side = r.side and o.name = 'Lead Artist');

------------------------------------------------------------------------------------------
-- Grants
------------------------------------------------------------------------------------------
revoke all on function app.sales_takes_leads_guard() from public;
revoke all on function app.sales_takes_leads_follow_role() from public;
revoke all on function app.sales_holds_leads(uuid) from public;
revoke all on function app.sales_strands_leads(uuid) from public;
revoke all on function app.qc_membership_gone() from public;
revoke all on function app.one_role_guard() from public;
grant execute on function app.sales_takes_leads_guard() to xp_app;
grant execute on function app.sales_takes_leads_follow_role() to xp_app;
grant execute on function app.sales_strands_leads(uuid) to xp_app;
grant execute on function app.one_role_guard() to xp_app;
