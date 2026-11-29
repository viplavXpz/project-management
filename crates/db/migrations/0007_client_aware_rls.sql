-- Client-aware row-level security on the Plan 1 tables (closes Plan 1's launch blocker 3).
--
-- Until now people, project members, invitations and the audit log were scoped to the studio
-- only, and the application's permission check was the only thing keeping a client from reading
-- them. A client who reached those tables directly could have listed artists and staff.
-- From here a client context sees:
--   * users: themself, the client-side people on projects they can see, and people they invited;
--     never a studio-side user (artist names are not for clients);
--   * project_members: only client-side members (rows with a project role), never studio
--     assignees;
--   * invitations: only client-side invitations to projects they can see;
--   * audit_events: nothing (they may still append their own actions).
-- Studio contexts keep exactly what they had.

-- Client-side users a client context may see besides themself. SECURITY DEFINER for the same
-- reason as app.visible_project_ids(): it reads tables whose policies call it.
create function app.client_mate_user_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select pm.user_id
    from app.project_members pm
    join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id
    where pm.project_id in (select app.visible_project_ids())
      and pm.role_id is not null
      and pm.status <> 'removed'
      and u.side = 'client'
    union
    select i.user_id
    from app.invitations i
    where i.invited_by = app.current_user_id()
      and i.side = 'client'
$$;
revoke all on function app.client_mate_user_ids() from public;
grant execute on function app.client_mate_user_ids() to xp_app;

-- Inviting someone must work the same whoever is invited, and must not reveal to a client lead
-- whether an address already has an account (ruling R21). The two lookups below therefore see
-- every user of the studio regardless of the caller's row-level view, and return only what the
-- invite flow already used: id, side, status. A client context may create only client users.
create function app.invite_find_user(p_identifier text)
returns table (id uuid, side text, status text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.side, u.status
    from app.users u
    where u.studio_id = app.current_studio_id()
      and (u.email operator(public.=) p_identifier::public.citext or u.phone = p_identifier)
    limit 1
$$;

create function app.invite_insert_user(p_side text, p_display_name text, p_email text, p_phone text)
returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if app.current_studio_id() is null then
        return null;
    end if;
    if app.current_side() = 'client' and p_side <> 'client' then
        raise exception 'client contexts may only create client users' using errcode = '42501';
    end if;
    insert into app.users (studio_id, side, display_name, email, phone, status)
    values (app.current_studio_id(), p_side, p_display_name, p_email::public.citext, p_phone, 'invited')
    on conflict do nothing
    returning app.users.id into v_id;
    return v_id;
end
$$;
revoke all on function app.invite_find_user(text) from public;
revoke all on function app.invite_insert_user(text, text, text, text) from public;
grant execute on function app.invite_find_user(text) to xp_app;
grant execute on function app.invite_insert_user(text, text, text, text) to xp_app;

-- users
drop policy app_studio on app.users;
create policy app_studio on app.users as permissive for all to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and (
            (select app.current_side()) = 'studio'
            or id = (select app.current_user_id())
            or id in (select app.client_mate_user_ids())
        )
    )
    with check (
        studio_id = (select app.current_studio_id())
        and ((select app.current_side()) = 'studio' or side = 'client')
    );

-- project_members
drop policy app_visible on app.project_members;
create policy app_visible on app.project_members as permissive for all to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or role_id is not null)
    )
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or role_id is not null)
    );

-- invitations
drop policy app_studio on app.invitations;
create policy app_studio on app.invitations as permissive for all to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and (
            (select app.current_side()) = 'studio'
            or (side = 'client' and project_id in (select app.visible_project_ids()))
        )
    )
    with check (
        studio_id = (select app.current_studio_id())
        and (
            (select app.current_side()) = 'studio'
            or (side = 'client' and project_id in (select app.visible_project_ids()))
        )
    );

-- audit_events: read by studio users only; anyone in the studio may append.
drop policy app_studio on app.audit_events;
create policy app_select on app.audit_events as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');
create policy app_insert on app.audit_events as permissive for insert to xp_app
    with check (studio_id = (select app.current_studio_id()));
