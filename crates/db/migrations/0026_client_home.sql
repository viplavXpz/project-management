-- Plan 6 (client home and progress), slice S2. Sections:
--   1. The project's client contact (`projects.contact_user_id`), its default (the creator), its
--      backfill from the audit log, and the guard that only studio users may change it.
--   2. `app.project_contact()`: the client-safe read of that contact (name and email only).
--   3. The studio note's `send_to_client` flag.
--
-- Owner override (1 Dec 2026): there is no WhatsApp number for clients to see, so nothing in this
-- migration stores or returns one. The contact is a name and an email.

------------------------------------------------------------------------------------------
-- 1. The contact
------------------------------------------------------------------------------------------

alter table app.projects
    add column contact_user_id uuid null,
    add column contact_side    text not null default 'studio' check (contact_side = 'studio'),
    add constraint projects_contact_fk
        foreign key (contact_user_id, studio_id, contact_side) references app.users (id, studio_id, side);

grant update (contact_user_id) on app.projects to xp_app;

-- Eligible: an active studio user who is not a freelancer and whose studio role holds
-- studio_note.post (in practice Lead and Admin). Reads the role tables directly; it must not
-- depend on domain::can(). Internal ("_raw"): only the definer functions below call it, so a
-- client's session can never ask it anything.
create function app.contact_eligible_raw(p_user uuid, p_studio uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id
        where u.id = p_user
          and u.studio_id = p_studio
          and u.side = 'studio'
          and u.status = 'active'
          and not m.is_freelancer
          and rc.cap_key = 'studio_note.post'
    )
$$;
revoke all on function app.contact_eligible_raw(uuid, uuid) from public;

-- The same question for the studio's own requests (the contact picker, setting the contact):
-- a studio caller, about their own studio. Anyone else gets false.
create function app.contact_eligible(p_user uuid, p_studio uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_side() = 'studio'
       and p_studio = app.current_studio_id()
       and app.contact_eligible_raw(p_user, p_studio)
$$;
revoke all on function app.contact_eligible(uuid, uuid) from public;
grant execute on function app.contact_eligible(uuid, uuid) to xp_app;

-- New projects default to their creator when the creator is eligible.
create function app.projects_default_contact() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if new.contact_user_id is null and v_user is not null
       and app.contact_eligible_raw(v_user, new.studio_id) then
        new.contact_user_id := v_user;
    end if;
    return new;
end
$$;
revoke all on function app.projects_default_contact() from public;
grant execute on function app.projects_default_contact() to xp_app;
create trigger projects_default_contact before insert on app.projects
    for each row execute function app.projects_default_contact();

-- Clients may update some project columns inside a change window (policy app_update); the
-- contact is never theirs to change.
create function app.projects_contact_guard() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.contact_user_id is distinct from old.contact_user_id
       and app.current_user_id() is not null
       and app.current_side() is distinct from 'studio' then
        raise exception 'only studio users set the client contact' using errcode = '42501';
    end if;
    return new;
end
$$;
revoke all on function app.projects_contact_guard() from public;
grant execute on function app.projects_contact_guard() to xp_app;
create trigger projects_contact_guard before update on app.projects
    for each row execute function app.projects_contact_guard();

-- Backfill: the actor of each project's earliest `project.created` entry, under the same rule.
update app.projects p
set contact_user_id = created.actor
from (
    select distinct on (a.target_id) a.target_id as project_id, a.actor_user_id as actor
    from app.audit_events a
    where a.action = 'project.created' and a.target_id is not null and a.actor_user_id is not null
    order by a.target_id, a.at, a.id
) created
where p.id = created.project_id
  and p.contact_user_id is null
  and app.contact_eligible_raw(created.actor, p.studio_id);

------------------------------------------------------------------------------------------
-- 2. What a client may read of the contact
------------------------------------------------------------------------------------------
-- Clients cannot read app.users rows of studio people. This returns the display name and email
-- of the project's contact, for a project the caller can see, and only while the contact is still
-- eligible; otherwise no row. Never an id.
create function app.project_contact(p_project uuid) returns table (display_name text, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.display_name, u.email::text
    from app.projects p
    join app.users u on u.id = p.contact_user_id and u.studio_id = p.studio_id
    where p.id = p_project
      and p.id in (select app.visible_project_ids())
      and app.contact_eligible_raw(u.id, p.studio_id)
$$;
revoke all on function app.project_contact(uuid) from public;
grant execute on function app.project_contact(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. "Also send to the client"
------------------------------------------------------------------------------------------
-- Plan 7 may add the same column (`if not exists`), and must not alter the constraint.
alter table app.studio_notes add column if not exists send_to_client boolean not null default false;
alter table app.studio_notes
    add constraint studio_notes_send_needs_body check (not send_to_client or body <> '');
